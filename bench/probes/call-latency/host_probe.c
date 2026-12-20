// call-latency host probe: time one device call through a stock adb server, broken into the
// smart-socket requests adb2 and stock make, plus alternative routes. Raw protocol, no adb2 code,
// so the numbers are the floor of each route, not of an implementation.
//
// Build: cc -O2 -o host_probe host_probe.c
// Use:   host_probe -p <server port> -s <serial> -m <mode>[,<mode>...] -n <iterations>
//        Modes run interleaved (one iteration of each mode per round) so host load drifts hit
//        every mode alike. Prints, per mode, median/p10/p90 in microseconds, and verifies each
//        call's result (exit code 0 from the device; the agent modes check the agent's reply).
//
// Modes (each iteration is one complete call; every connection is fresh, as for a CLI process):
//   ver      host:version alone (1 connection)
//   feat     host-serial:<s>:features alone (1 connection)
//   tport    host:tport:serial:<s> alone, then close (1 connection)
//   s3       ver + feat + tport/shell,v2:true      == adb2 native `shell true` today (3 conns)
//   s2       feat + tport/shell,v2:true            (version check skipped)
//   s1       tport/shell,v2:true                   (version and feature checks skipped)
//   x1       tport/exec:true                       (exec-out; no shell protocol)
//   v1       tport/shell:true                      (shell v1, raw)
//   l0       tport/localabstract:cl.null           agent replies at once: transport floor
//   ls       tport/localabstract:cl.spawn + "true" agent posix_spawn(sh -c true)
//   lf       tport/localabstract:cl.fork  + "true" agent fork+execve(sh -c true)
//   lp       tport/localabstract:cl.pool  + "true" agent hands to a pre-exec'd sh (eval)
//   s1e      s1, but also wait for EOF after the exit packet (what stock and adb2 do)
//   abb2     tport/abb:package\0list\0packages  (shell protocol: exit status + stderr)
//   abb      tport/abb_exec:package\0list\0packages  (no sh, no cmd/app_process fork)
//   pmsh     tport/shell,v2:pm list packages        (what `adb shell pm list packages` does)
//   -c CMD   run CMD instead of `true`; -v prints one call per mode (status + output hex) to
//            verify the routes against `adb shell CMD` before timing them.
//   pipe     tport and shell,v2:true in ONE write (sockets.cpp:893-896 says this loses the
//            second request; 1 s timeout, counted as a failure)
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

static int port = 5037;
static const char *serial = NULL;
static const char *cmd = "true";
static int tmo = 30;
static char outbuf[1 << 20];
static size_t outlen;
static void cap(const void *b, size_t n) {
    if (outlen + n <= sizeof outbuf) memcpy(outbuf + outlen, b, n), outlen += n;
}

static uint64_t now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000ull + t.tv_nsec;
}

static int conn(void) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    int one = 1;
    setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
    struct timeval tv = {tmo, 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    struct sockaddr_in a = {0};
    a.sin_family = AF_INET;
    a.sin_port = htons(port);
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (connect(fd, (struct sockaddr *)&a, sizeof a) < 0) {
        close(fd);
        return -1;
    }
    return fd;
}

static int readn(int fd, void *b, size_t n) {
    size_t got = 0;
    while (got < n) {
        ssize_t r = read(fd, (char *)b + got, n - got);
        if (r <= 0) return -1;
        got += r;
    }
    return 0;
}

static int fmt_req(char *out, const char *s) {
    int n = (int)strlen(s);
    sprintf(out, "%04x%s", n, s);
    return n + 4;
}

static int send_req(int fd, const char *s) {
    char b[1100];
    int n = fmt_req(b, s);
    return write(fd, b, n) == n ? 0 : -1;
}

static int okay(int fd) {
    char b[4];
    if (readn(fd, b, 4)) return -1;
    return memcmp(b, "OKAY", 4) == 0 ? 0 : -1;
}

static int read_len_payload(int fd) {
    char h[5] = {0};
    if (readn(fd, h, 4)) return -1;
    int n = (int)strtol(h, NULL, 16);
    char b[65536];
    if (n > (int)sizeof b) return -1;
    return readn(fd, b, n);
}

static int host_query(const char *q) {
    int fd = conn();
    if (fd < 0) return -1;
    int r = send_req(fd, q) || okay(fd) || read_len_payload(fd);
    close(fd);
    return r ? -1 : 0;
}

static int tport(void) {
    int fd = conn();
    if (fd < 0) return -1;
    char q[256];
    snprintf(q, sizeof q, "host:tport:serial:%s", serial);
    char id[8];
    if (send_req(fd, q) || okay(fd) || readn(fd, id, 8)) {
        close(fd);
        return -1;
    }
    return fd;
}

// shell v2 packets: id(1) len(4 LE) data. id 3 = exit (shell_protocol.h kIdExit).
static int shell_v2_exit(int fd) {
    for (;;) {
        unsigned char h[5];
        if (readn(fd, h, 5)) return -1;
        uint32_t n = h[1] | h[2] << 8 | h[3] << 16 | (uint32_t)h[4] << 24;
        unsigned char b[65536];
        if (n > sizeof b || readn(fd, b, n)) return -1;
        if (h[0] == 1 || h[0] == 2) cap(b, n);
        if (h[0] == 3) return n == 1 ? b[0] : -1;
    }
}

static int drain_eof(int fd) {
    char b[4096];
    for (;;) {
        ssize_t r = read(fd, b, sizeof b);
        if (r == 0) return 0;
        if (r < 0) return -1;
        cap(b, r);
    }
}

// wait_eof: also wait for the stream to close after the exit packet, as stock and adb2 do today.
// adbd writes the exit packet last and then closes (daemon/shell_service.cpp:788-797).
static int svc_shell_v2_ex(int wait_eof) {
    int fd = tport();
    if (fd < 0) return -1;
    int r = -1;
    char svc[1100];
    snprintf(svc, sizeof svc, "shell,v2,raw:%s", cmd);
    if (!send_req(fd, svc) && !okay(fd)) r = shell_v2_exit(fd);
    if (r >= 0 && wait_eof && drain_eof(fd)) r = -1;
    close(fd);
    return r;
}

static int svc_shell_v2(void) { return svc_shell_v2_ex(0); }

static int svc_raw(const char *prefix) {
    char svc[1100];
    snprintf(svc, sizeof svc, "%s%s", prefix, cmd);
    int fd = tport();
    if (fd < 0) return -1;
    int r = -1;
    if (!send_req(fd, svc) && !okay(fd)) r = drain_eof(fd);
    close(fd);
    return r;
}

// Agent protocol (agentd.c): client writes "<command>\n"; the agent relays the command's
// stdout+stderr, then writes the exit status as one last byte and closes. cl.null replies 0
// without running anything.
static int svc_agent(const char *name) {
    int fd = tport();
    if (fd < 0) return -1;
    char svc[128];
    snprintf(svc, sizeof svc, "localabstract:%s", name);
    int r = -1;
    char line[1100];
    int ln = snprintf(line, sizeof line, "%s\n", cmd);
    if (!send_req(fd, svc) && !okay(fd) && write(fd, line, ln) == ln && !drain_eof(fd) &&
        outlen > 0) {
        r = (unsigned char)outbuf[--outlen];
    }
    close(fd);
    return r;
}

// abb_exec takes NUL-separated args (daemon/abb_service.cpp); the request length counts them.
// abb: (not abb_exec:) speaks the shell protocol, so it carries stderr and the exit status
// (daemon/abb.cpp:97-106).
static int svc_abb(int shell_protocol) {
    int fd = tport();
    if (fd < 0) return -1;
    static const char e[] = "abb_exec:package\0list\0packages";
    static const char a[] = "abb:package\0list\0packages";
    const char *svc = shell_protocol ? a : e;
    int n = (int)(shell_protocol ? sizeof a : sizeof e) - 1;
    char b[64];
    sprintf(b, "%04x", n);
    memcpy(b + 4, svc, n);
    int r = -1;
    if (write(fd, b, n + 4) == n + 4 && !okay(fd)) r = shell_protocol ? shell_v2_exit(fd) : drain_eof(fd);
    close(fd);
    return r;
}

static int pipelined(void) {
    int fd = conn();
    if (fd < 0) return -1;
    char q[256], b[600];
    snprintf(q, sizeof q, "host:tport:serial:%s", serial);
    int n = fmt_req(b, q);
    n += fmt_req(b + n, "shell,v2,raw:true");
    int r = -1;
    char id[8];
    if (write(fd, b, n) == n && !okay(fd) && !readn(fd, id, 8) && !okay(fd)) r = shell_v2_exit(fd);
    close(fd);
    return r;
}

static int run(const char *m) {
    char fq[256];
    snprintf(fq, sizeof fq, "host-serial:%s:features", serial);
    if (!strcmp(m, "ver")) return host_query("host:version");
    if (!strcmp(m, "feat")) return host_query(fq);
    if (!strcmp(m, "tport")) {
        int fd = tport();
        if (fd < 0) return -1;
        close(fd);
        return 0;
    }
    if (!strcmp(m, "s3")) return host_query("host:version") || host_query(fq) ? -1 : svc_shell_v2();
    if (!strcmp(m, "s2")) return host_query(fq) ? -1 : svc_shell_v2();
    if (!strcmp(m, "s1")) return svc_shell_v2();
    if (!strcmp(m, "x1")) return svc_raw("exec:");
    if (!strcmp(m, "v1")) return svc_raw("shell:");
    if (!strcmp(m, "l0")) return svc_agent("cl.null");
    if (!strcmp(m, "ls")) return svc_agent("cl.spawn");
    if (!strcmp(m, "lf")) return svc_agent("cl.fork");
    if (!strcmp(m, "lp")) return svc_agent("cl.pool");
    if (!strcmp(m, "abb")) return svc_abb(0);
    if (!strcmp(m, "abb2")) return svc_abb(1);
    if (!strcmp(m, "s1e")) return svc_shell_v2_ex(1);
    if (!strcmp(m, "pmsh")) {
        const char *c0 = cmd;
        cmd = "pm list packages";
        int r = svc_shell_v2();
        cmd = c0;
        return r;
    }
    if (!strcmp(m, "pipe")) {
        tmo = 1;
        int r = pipelined();
        tmo = 30;
        return r;
    }
    fprintf(stderr, "unknown mode %s\n", m);
    exit(2);
}

static int cmp64(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return x < y ? -1 : x > y;
}

int main(int argc, char **argv) {
    char *modes = "s1";
    int n = 100;
    int c;
    int verify = 0;
    while ((c = getopt(argc, argv, "p:s:m:n:c:v")) != -1) {
        if (c == 'c') cmd = optarg;
        if (c == 'v') verify = 1;
        if (c == 'p') port = atoi(optarg);
        if (c == 's') serial = optarg;
        if (c == 'm') modes = optarg;
        if (c == 'n') n = atoi(optarg);
    }
    if (!serial) {
        fprintf(stderr, "need -s serial\n");
        return 2;
    }
    char *list[32];
    int k = 0;
    for (char *t = strtok(strdup(modes), ","); t && k < 32; t = strtok(NULL, ",")) list[k++] = t;
    uint64_t *ns = calloc((size_t)k * n, sizeof *ns);
    int *fails = calloc(k, sizeof *fails);
    if (verify) {  // one call per mode: print its exit status and output bytes (hex)
        int bad = 0;
        for (int j = 0; j < k; j++) {
            outlen = 0;
            int r = run(list[j]);
            printf("%s\tstatus=%d\tout=", list[j], r);
            for (size_t i = 0; i < outlen; i++) printf("%02x", (unsigned char)outbuf[i]);
            printf("\n");
            bad |= r < 0;
        }
        return bad;
    }
    if (n > 1)
        for (int w = 0; w < k; w++) run(list[w]);  // warm-up, not counted
    for (int i = 0; i < n; i++) {
        for (int j = 0; j < k; j++) {
            uint64_t t0 = now_ns();
            outlen = 0;
            int r = run(list[j]);
            ns[j * n + i] = now_ns() - t0;
            if (r != 0) fails[j]++;
        }
    }
    printf("mode\tn\tfail\tmedian_us\tp10_us\tp90_us\tmean_us\n");
    for (int j = 0; j < k; j++) {
        uint64_t *v = ns + (size_t)j * n;
        double sum = 0;
        for (int i = 0; i < n; i++) sum += v[i];
        qsort(v, n, sizeof *v, cmp64);
        printf("%s\t%d\t%d\t%.0f\t%.0f\t%.0f\t%.0f\n", list[j], n, fails[j], v[n / 2] / 1e3,
               v[n / 10] / 1e3, v[n * 9 / 10] / 1e3, sum / n / 1e3);
    }
    int bad = 0;
    for (int j = 0; j < k; j++) bad |= fails[j] != 0 && strcmp(list[j], "pipe") != 0;
    return bad;
}
