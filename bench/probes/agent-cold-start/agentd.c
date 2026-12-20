/* agentd: resident-agent probe (device side). NOT the real adb2-agent: it answers GETPROP only,
 * to measure what a resident, socket-reachable agent costs per one-shot CLI call.
 *
 *   agentd start abs <name>  <secretfile> <ttl_s>   listen on @<name> (abstract), daemonize
 *   agentd start fs  <path>  <secretfile> <ttl_s>   listen on a filesystem socket
 *   agentd start tcp <port>  <secretfile> <ttl_s>   listen on 127.0.0.1:<port>
 *   agentd stdio                                    serve one session on stdin/stdout, no auth
 *
 *   agentd start absn <name> <secretfile> <ttl_s>  same as abs but NO auth (measures auth cost only)
 *
 * Session (socket modes): on accept the server sends nonce_s[16] unprompted; the client sends
 * nonce_c[16] + HMAC(secret,"C"||nonce_s||nonce_c)[32] together with its first request; the server
 * checks it and replies HMAC(secret,"S"||nonce_s||nonce_c)[32] (proves it knows the secret: an app
 * squatting the name cannot) and then serves. Both nonces make a captured hello useless (no replay).
 * Request: u32le len + property name. Response: u32le len + value.
 * Idle TTL: the daemon exits when no NEW connection arrives for <ttl_s> seconds (a held session does
 * not count; a real agent would also count requests). One thread per connection.
 */
#include "sha256.h"
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/system_properties.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static int rd(int fd, void *b, size_t n) { size_t g = 0; while (g < n) { ssize_t r = read(fd, (char*)b + g, n - g); if (r <= 0) { if (r < 0 && errno == EINTR) continue; return -1; } g += r; } return 0; }
static int wr(int fd, const void *b, size_t n) { size_t g = 0; while (g < n) { ssize_t r = write(fd, (const char*)b + g, n - g); if (r <= 0) { if (r < 0 && errno == EINTR) continue; return -1; } g += r; } return 0; }

static int serve(int in, int out) {
  for (;;) {
    uint32_t len; char name[256]; char val[PROP_VALUE_MAX + 1];
    if (rd(in, &len, 4)) return 0;
    if (len >= sizeof name) return -1;
    if (rd(in, name, len)) return -1;
    name[len] = 0;
    int n = __system_property_get(name, val);
    uint32_t vl = n < 0 ? 0 : (uint32_t)n;
    char buf[4 + PROP_VALUE_MAX + 1]; memcpy(buf, &vl, 4); memcpy(buf + 4, val, vl);
    if (wr(out, buf, 4 + vl)) return -1;
  }
}

static uint8_t secret[32];
/* one thread per connection: a held session (host daemon) must not block one-shot clients */
static int noauth;
/* one thread per connection: a held session (host daemon) must not block one-shot clients */
static void *conn(void *arg) {
  int c = (int)(intptr_t)arg;
  /* the proof and the first answer are two small writes: without NODELAY, Nagle + delayed ACK
   * hold the second for ~40 ms on TCP (measured: resident_tcp 50 ms before this line) */
  int one = 1; setsockopt(c, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one); /* fails harmlessly on AF_UNIX */
  if (noauth) { serve(c, c); close(c); return NULL; }
  struct timeval tv = { 5, 0 }; setsockopt(c, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
  uint8_t ns[32], hello[48], want[32], proof[32];   /* ns = nonce_s || nonce_c */
  arc4random_buf(ns, 16);
  if (!wr(c, ns, 16) && !rd(c, hello, 48)) {
    memcpy(ns + 16, hello, 16);
    hmac256(secret, "C", ns, 32, want);
    if (ct_eq(want, hello + 16, 32)) {
      hmac256(secret, "S", ns, 32, proof);
      tv.tv_sec = 0; setsockopt(c, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv); /* authenticated: no idle cut */
      if (!wr(c, proof, 32)) serve(c, c);
    }
  }
  close(c);
  return NULL;
}

int main(int argc, char **argv) {
  if (argc >= 2 && !strcmp(argv[1], "stdio")) return serve(0, 1);
  if (argc != 6 || strcmp(argv[1], "start")) { fprintf(stderr, "usage: see source\n"); return 2; }
  const char *mode = argv[2], *addr = argv[3];
  if (!strcmp(mode, "absn")) { noauth = 1; mode = "abs"; }
  int ttl = atoi(argv[5]);
  { int f = open(argv[4], O_RDONLY | O_CLOEXEC); struct stat st;
    if (f < 0 || fstat(f, &st) || (st.st_mode & 077) || st.st_uid != getuid() || rd(f, secret, 32)) { printf("ERR secret\n"); return 3; }
    close(f); }
  int ls;
  if (!strcmp(mode, "tcp")) {
    ls = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    struct sockaddr_in a = {0}; a.sin_family = AF_INET; a.sin_port = htons(atoi(addr)); a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(ls, (void*)&a, sizeof a)) { printf(errno == EADDRINUSE ? "RUNNING\n" : "ERR bind %d\n", errno); return errno == EADDRINUSE ? 0 : 4; }
  } else {
    ls = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    struct sockaddr_un a = {0}; a.sun_family = AF_UNIX; socklen_t sl;
    if (!strcmp(mode, "abs")) { a.sun_path[0] = 0; strncpy(a.sun_path + 1, addr, sizeof a.sun_path - 2); sl = offsetof(struct sockaddr_un, sun_path) + 1 + strlen(addr); }
    else { unlink(addr); strncpy(a.sun_path, addr, sizeof a.sun_path - 1); sl = sizeof a; }
    mode_t old = umask(077);
    if (bind(ls, (void*)&a, sl)) { printf(errno == EADDRINUSE ? "RUNNING\n" : "ERR bind %d\n", errno); return errno == EADDRINUSE ? 0 : 4; }
    umask(old);
  }
  listen(ls, 16);
  fflush(stdout);
  pid_t p = fork();
  if (p < 0) return 5;
  /* Parent waits until the first child has left this process group (setsid) and forked the daemon:
   * if the parent exits first, the end of the exec: stream can take the still-grouped child with it
   * (observed: the daemon vanished in some runs when started as `exec:agentd start ...`). */
  if (p > 0) { int st; waitpid(p, &st, 0); printf("READY\n"); return 0; }
  setsid();
  if (fork() > 0) _exit(0);
  signal(SIGHUP, SIG_IGN); signal(SIGPIPE, SIG_IGN);
  int dn = open("/dev/null", O_RDWR); dup2(dn, 0); dup2(dn, 1); dup2(dn, 2); if (dn > 2) close(dn);
  chdir("/");
  struct pollfd pf = { ls, POLLIN, 0 };
  for (;;) {
    int r = poll(&pf, 1, ttl * 1000);
    if (r == 0) _exit(0);             /* idle TTL */
    if (r < 0) continue;
    int c = accept4(ls, NULL, NULL, SOCK_CLOEXEC);
    if (c < 0) continue;
    pthread_t t; if (pthread_create(&t, NULL, conn, (void*)(intptr_t)c)) close(c); else pthread_detach(t);
  }
}
