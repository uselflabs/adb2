// call-latency device probe (throwaway, not adb2-agent). Two jobs:
//
//   agentd serve   Resident daemon on abstract unix sockets, reached from the host through adbd
//                  with `host:tport:..` + `localabstract:<name>`, which adbd serves by connecting
//                  a socket (no fork in adbd). Protocol: client writes "<command>\n"; the agent
//                  runs it with stdin = /dev/null and stdout/stderr = the connection, then writes
//                  one byte, the exit status, and closes.
//                    cl.null   reply 0 at once, run nothing (the transport floor)
//                    cl.spawn  posix_spawn(/system/bin/sh -c cmd)   (bionic: vfork-style)
//                    cl.fork   fork() + execve(/system/bin/sh -c cmd)
//                    cl.pool   hand cmd to a shell that was spawned before the request and waits
//                              in `read`; it runs the command with `eval` (stdout/err relayed)
//                  Only uid 0 (root) and 2000 (shell) may connect (SO_PEERCRED).
//   agentd bench N Time, inside the device, the process-creation part of each route, N times.
//
// Build: aarch64-linux-android30-clang -O2 -static -o agentd agentd.c
#define _GNU_SOURCE
#include <errno.h>
#include <stddef.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

extern char **environ;
#define SH "/system/bin/sh"

static uint64_t now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000ull + t.tv_nsec;
}

static int listen_abstract(const char *name) {
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    struct sockaddr_un a = {0};
    a.sun_family = AF_UNIX;
    size_t n = strlen(name);
    memcpy(a.sun_path + 1, name, n);
    if (bind(fd, (struct sockaddr *)&a, offsetof(struct sockaddr_un, sun_path) + 1 + n) < 0 ||
        listen(fd, 16) < 0) {
        perror(name);
        exit(1);
    }
    return fd;
}

static int status_byte(int st) {
    if (WIFEXITED(st)) return WEXITSTATUS(st);
    if (WIFSIGNALED(st)) return 128 + WTERMSIG(st);
    return 255;
}

static int run_spawn(const char *cmd, int out) {
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    if (out >= 0) {
        posix_spawn_file_actions_adddup2(&fa, out, 1);
        posix_spawn_file_actions_adddup2(&fa, out, 2);
    }
    char *argv[] = {"sh", "-c", (char *)cmd, NULL};
    pid_t pid;
    int e = posix_spawn(&pid, SH, &fa, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    if (e) return 255;
    int st;
    waitpid(pid, &st, 0);
    return status_byte(st);
}

static int run_fork(const char *cmd, int out) {
    pid_t pid = fork();
    if (pid == 0) {
        int dn = open("/dev/null", O_RDONLY);
        dup2(dn, 0);
        if (out >= 0) {
            dup2(out, 1);
            dup2(out, 2);
        }
        char *argv[] = {"sh", "-c", (char *)cmd, NULL};
        execve(SH, argv, environ);
        _exit(127);
    }
    int st;
    waitpid(pid, &st, 0);
    return status_byte(st);
}

// A pre-spawned shell: stdin = command pipe, stdout/stderr = output pipe.
struct pooled {
    pid_t pid;
    int cmd_w, out_r;
};

static struct pooled prespawn(void) {
    int c[2], o[2];
    pipe2(c, O_CLOEXEC);
    pipe2(o, O_CLOEXEC);
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_adddup2(&fa, c[0], 0);
    posix_spawn_file_actions_adddup2(&fa, o[1], 1);
    posix_spawn_file_actions_adddup2(&fa, o[1], 2);
    // `read` the command line, put /dev/null on stdin (as the other routes), then eval it.
    char *argv[] = {"sh", "-c", "IFS= read -r c; exec </dev/null; eval \"$c\"", NULL};
    struct pooled p = {-1, -1, -1};
    if (posix_spawn(&p.pid, SH, &fa, NULL, argv, environ) == 0) {
        p.cmd_w = c[1];
        p.out_r = o[0];
    } else {
        close(c[1]);
        close(o[0]);
    }
    close(c[0]);
    close(o[1]);
    posix_spawn_file_actions_destroy(&fa);
    return p;
}

static int run_pooled(struct pooled p, const char *cmd, int out) {
    size_t n = strlen(cmd);
    char *line = malloc(n + 2);
    memcpy(line, cmd, n);
    line[n] = '\n';
    write(p.cmd_w, line, n + 1);
    free(line);
    close(p.cmd_w);
    char b[4096];
    ssize_t r;
    while ((r = read(p.out_r, b, sizeof b)) > 0)
        if (out >= 0) write(out, b, r);
    close(p.out_r);
    int st;
    waitpid(p.pid, &st, 0);
    return status_byte(st);
}

static int peer_ok(int fd) {
    struct ucred cr;
    socklen_t l = sizeof cr;
    return getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &cr, &l) == 0 && (cr.uid == 0 || cr.uid == 2000);
}

static int read_line(int fd, char *b, size_t cap) {
    size_t n = 0;
    while (n + 1 < cap) {
        ssize_t r = read(fd, b + n, 1);
        if (r <= 0) return -1;
        if (b[n] == '\n') break;
        n++;
    }
    b[n] = 0;
    return 0;
}

static int serve(void) {
    signal(SIGPIPE, SIG_IGN);
    const char *names[] = {"cl.null", "cl.spawn", "cl.fork", "cl.pool"};
    struct pollfd pf[4];
    for (int i = 0; i < 4; i++) pf[i] = (struct pollfd){listen_abstract(names[i]), POLLIN, 0};
    struct pooled ready = prespawn();
    for (;;) {
        if (poll(pf, 4, -1) < 0) continue;
        for (int i = 0; i < 4; i++) {
            if (!(pf[i].revents & POLLIN)) continue;
            int c = accept4(pf[i].fd, NULL, NULL, SOCK_CLOEXEC);
            if (c < 0) continue;
            char cmd[4096];
            if (!peer_ok(c) || read_line(c, cmd, sizeof cmd)) {
                close(c);
                continue;
            }
            unsigned char st = 0;
            if (i == 1) st = run_spawn(cmd, c);
            if (i == 2) st = run_fork(cmd, c);
            if (i == 3) {
                st = ready.pid > 0 ? run_pooled(ready, cmd, c) : run_spawn(cmd, c);
            }
            write(c, &st, 1);
            close(c);
            if (i == 3) ready = prespawn();  // refill after the reply: off the caller's path
        }
    }
}

static int cmp64(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return x < y ? -1 : x > y;
}

static void report(const char *what, uint64_t *v, int n) {
    qsort(v, n, sizeof *v, cmp64);
    printf("%s\t%d\t%.0f\t%.0f\t%.0f\n", what, n, v[n / 2] / 1e3, v[n / 10] / 1e3,
           v[n * 9 / 10] / 1e3);
}

static int bench(int n) {
    uint64_t *a = calloc(n, 8), *b = calloc(n, 8), *c = calloc(n, 8), *d = calloc(n, 8),
             *e = calloc(n, 8);
    struct pooled p = prespawn();
    usleep(20000);
    for (int i = 0; i < n; i++) {
        uint64_t t = now_ns();
        run_fork("true", -1);
        a[i] = now_ns() - t;
        t = now_ns();
        run_spawn("true", -1);
        b[i] = now_ns() - t;
        t = now_ns();
        run_pooled(p, "true", -1);
        c[i] = now_ns() - t;
        p = prespawn();
        usleep(5000);  // let the pooled shell finish starting: the pool is refilled off-path
        t = now_ns();
        pid_t pid = fork();
        if (pid == 0) _exit(0);
        int st;
        waitpid(pid, &st, 0);
        d[i] = now_ns() - t;
        t = now_ns();
        char *argv[] = {"true", NULL};
        pid_t q;
        posix_spawn(&q, "/system/bin/true", NULL, NULL, argv, environ);
        waitpid(q, &st, 0);
        e[i] = now_ns() - t;
    }
    printf("route\tn\tmedian_us\tp10_us\tp90_us\n");
    report("fork+exec sh -c true", a, n);
    report("posix_spawn sh -c true", b, n);
    report("pooled sh: eval true", c, n);
    report("fork+_exit (no exec)", d, n);
    report("posix_spawn /system/bin/true (no sh)", e, n);
    return 0;
}

int main(int argc, char **argv) {
    if (argc >= 2 && !strcmp(argv[1], "serve")) return serve();
    if (argc >= 3 && !strcmp(argv[1], "bench")) return bench(atoi(argv[2]));
    fprintf(stderr, "usage: agentd serve | agentd bench N\n");
    return 2;
}
