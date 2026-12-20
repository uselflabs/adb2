/* hostd: host daemon probe. Holds ONE authenticated localabstract session to agentd and serves
 * CLI processes on a unix socket (u32le len + name -> u32le len + value), serially.
 *   hostd <adb-port> <serial> <abs-name> <secretfile> <unix-path> */
#include "sha256.h"
#include <arpa/inet.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
static int rd(int fd, void *b, size_t n) { size_t g = 0; while (g < n) { ssize_t r = read(fd, (char*)b + g, n - g); if (r <= 0) return -1; g += r; } return 0; }
static void die(const char *m) { fprintf(stderr, "hostd: %s\n", m); exit(1); }
int main(int c, char **v) {
  if (c != 6) die("usage");
  signal(SIGPIPE, SIG_IGN);
  uint8_t secret[32]; { int f = open(v[4], O_RDONLY); if (f < 0 || rd(f, secret, 32)) die("secret"); close(f); }
  int s = socket(AF_INET, SOCK_STREAM, 0);
  struct sockaddr_in a = {0}; a.sin_family = AF_INET; a.sin_port = htons(atoi(v[1])); a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  if (connect(s, (void*)&a, sizeof a)) die("connect");
  char req[600], st[5] = {0}; char svc[300]; snprintf(svc, sizeof svc, "localabstract:%s", v[3]);
  int n = snprintf(req, sizeof req, "%04xhost:transport:%s", (unsigned)(15 + strlen(v[2])), v[2]);
  write(s, req, n); if (rd(s, st, 4) || strcmp(st, "OKAY")) die("transport");
  n = snprintf(req, sizeof req, "%04x%s", (unsigned)strlen(svc), svc);
  write(s, req, n); if (rd(s, st, 4) || strcmp(st, "OKAY")) die("open");
  uint8_t ns[32], hello[48], proof[32], want[32]; if (rd(s, ns, 16)) die("nonce");
  arc4random_buf(hello, 16); memcpy(ns + 16, hello, 16); hmac256(secret, "C", ns, 32, hello + 16);
  write(s, hello, 48); if (rd(s, proof, 32)) die("proof"); hmac256(secret, "S", ns, 32, want); if (!ct_eq(proof, want, 32)) die("bad proof");
  int ls = socket(AF_UNIX, SOCK_STREAM, 0); struct sockaddr_un u = {0}; u.sun_family = AF_UNIX; strncpy(u.sun_path, v[5], sizeof u.sun_path - 1);
  unlink(v[5]); umask(077); if (bind(ls, (void*)&u, sizeof u) || listen(ls, 16)) die("bind"); /* 0600: only this user */
  printf("READY\n"); fflush(stdout);
  for (;;) {
    int cl = accept(ls, NULL, NULL); if (cl < 0) continue;
    uint32_t l; char buf[600];
    while (!rd(cl, &l, 4) && l < 300 && !rd(cl, buf + 4, l)) {
      memcpy(buf, &l, 4); write(s, buf, 4 + l);
      uint32_t vl; if (rd(s, &vl, 4) || vl > 300 || rd(s, buf + 4, vl)) die("agent gone");
      memcpy(buf, &vl, 4); write(cl, buf, 4 + vl);
    }
    close(cl);
  }
}
