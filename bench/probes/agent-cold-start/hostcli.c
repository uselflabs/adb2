/* hostcli: one-shot host client, the lower bound of what an adb2 CLI process pays per call.
 *   hostcli <adb-port> <serial> exec  <cmd>                 one exec: stream, print output
 *   hostcli <adb-port> <serial> stdio <agentd-path> <prop>  exec: the agent, one GETPROP, no auth
 *   hostcli <adb-port> <serial> abs   <name> <prop> <secretfile>   localabstract:<name>
 *   hostcli <adb-port> <serial> fs    <path> <prop> <secretfile>   localfilesystem:<path>
 *   hostcli <adb-port> <serial> tcp   <port> <prop> <secretfile>   tcp:<port>
 *   hostcli <adb-port> <serial> absn  <name> <prop>                same, agent without auth
 *   hostcli <adb-port> <serial> auto  <name> <prop> <secretfile> <agentd-path>
 *           localabstract:<name>; if nothing listens, start the daemon over exec: and retry
 *   hostcli <adb-port> <serial> agent2 <adb2-agent-path> <prop>     exec: the REAL adb2-agent,
 *           read magic + HELLO, one v2 GETPROP (no file check, no root check)
 *   hostcli - - unix <socket> <prop>                        ask the host daemon (hostd)
 * Prints the value plus "\n" (like getprop). Exit 1 on any failure (message on stderr). */
#include "sha256.h"
#include <arpa/inet.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
static int rd(int fd, void *b, size_t n) { size_t g = 0; while (g < n) { ssize_t r = read(fd, (char*)b + g, n - g); if (r <= 0) return -1; g += r; } return 0; }
static void die(const char *m) { fprintf(stderr, "hostcli: %s\n", m); exit(1); }
static int adb_open_q(int port, const char *serial, const char *svc, int quiet) {
  int s = socket(AF_INET, SOCK_STREAM, 0);
  struct sockaddr_in a = {0}; a.sin_family = AF_INET; a.sin_port = htons(port); a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  if (connect(s, (void*)&a, sizeof a)) die("connect adb server");
  char req[1100], st[5] = {0};
  int n = snprintf(req, sizeof req, "%04xhost:transport:%s", (unsigned)(15 + strlen(serial)), serial);
  if (write(s, req, n) != n) die("write");
  if (rd(s, st, 4) || strcmp(st, "OKAY")) die("transport refused");
  n = snprintf(req, sizeof req, "%04x%s", (unsigned)strlen(svc), svc);
  if (write(s, req, n) != n) die("write");
  if (rd(s, st, 4)) die("service: no status");
  if (strcmp(st, "OKAY") && quiet) { close(s); return -1; }
  if (strcmp(st, "OKAY")) { char l[5] = {0}, m[256] = {0}; if (!rd(s, l, 4)) { int k = strtol(l, 0, 16); if (k > 255) k = 255; rd(s, m, k); } fprintf(stderr, "hostcli: FAIL %s\n", m); exit(1); }
  return s;
}
static int adb_try(int port, const char *serial, const char *svc); /* -1 when the service is refused */
static int adb_open(int port, const char *serial, const char *svc) { return adb_open_q(port, serial, svc, 0); }
static int adb_try(int port, const char *serial, const char *svc) { return adb_open_q(port, serial, svc, 1); }
static void getprop_req(int s, const char *prop, const uint8_t *pre, size_t pl) {
  uint8_t b[512]; uint32_t l = strlen(prop); memcpy(b, pre, pl); memcpy(b + pl, &l, 4); memcpy(b + pl + 4, prop, l);
  if (write(s, b, pl + 4 + l) != (ssize_t)(pl + 4 + l)) die("write req");
}
static void print_resp(int s) {
  uint32_t l; char v[200]; if (rd(s, &l, 4) || l > 199 || rd(s, v, l)) die("short response"); v[l] = '\n'; fwrite(v, 1, l + 1, stdout);
}
int main(int c, char **v) {
  if (c < 5) die("usage");
  const char *mode = v[3];
  if (!strcmp(mode, "exec")) {
    char svc[1100]; snprintf(svc, sizeof svc, "exec:%s", v[4]);
    int s = adb_open(atoi(v[1]), v[2], svc); char b[65536]; ssize_t r;
    while ((r = read(s, b, sizeof b)) > 0) fwrite(b, 1, r, stdout);
    return 0;
  }
  if (c < 6) die("usage");
  if (!strcmp(mode, "unix")) {
    int s = socket(AF_UNIX, SOCK_STREAM, 0); struct sockaddr_un a = {0}; a.sun_family = AF_UNIX; strncpy(a.sun_path, v[4], sizeof a.sun_path - 1);
    if (connect(s, (void*)&a, sizeof a)) die("connect hostd");
    getprop_req(s, v[5], NULL, 0); print_resp(s); return 0;
  }
  if (!strcmp(mode, "stdio")) {
    char svc[600]; snprintf(svc, sizeof svc, "exec:%s stdio", v[4]);
    int s = adb_open(atoi(v[1]), v[2], svc); getprop_req(s, v[5], NULL, 0); print_resp(s); return 0;
  }
  if (!strcmp(mode, "absn")) {
    char svc[600]; snprintf(svc, sizeof svc, "localabstract:%s", v[4]);
    int s = adb_open(atoi(v[1]), v[2], svc); getprop_req(s, v[5], NULL, 0); print_resp(s); return 0;
  }
  if (!strcmp(mode, "agent2")) {
    char svc[600]; snprintf(svc, sizeof svc, "exec:%s", v[4]);
    int s = adb_open(atoi(v[1]), v[2], svc);
    uint8_t hdr[8]; if (rd(s, hdr, 8) || memcmp(hdr, "A2AG", 4)) die("no magic");
    uint32_t hl; memcpy(&hl, hdr + 4, 4); uint8_t hb[256]; if (hl > sizeof hb || rd(s, hb, hl) || hb[0] != 0) die("no HELLO");
    uint8_t f[300]; uint32_t nl = strlen(v[5]), fl = 5 + nl; memcpy(f, &fl, 4); f[4] = 0x02; uint32_t id = 1; memcpy(f + 5, &id, 4); memcpy(f + 9, v[5], nl);
    if (write(s, f, 4 + fl) != (ssize_t)(4 + fl)) die("write");
    uint32_t rl; char val[300]; if (rd(s, &rl, 4) || rl < 5 || rl > 299 || rd(s, val, rl) || val[0] != 0) die("bad response");
    val[rl] = '\n'; fwrite(val + 5, 1, rl - 5 + 1, stdout); return 0;
  }
  if (c < 7) die("usage");
  uint8_t secret[32]; { int f = open(v[6], O_RDONLY); if (f < 0 || rd(f, secret, 32)) die("secret"); close(f); }
  char svc[600];
  if (!strcmp(mode, "abs")) snprintf(svc, sizeof svc, "localabstract:%s", v[4]);
  else if (!strcmp(mode, "fs")) snprintf(svc, sizeof svc, "localfilesystem:%s", v[4]);
  else if (!strcmp(mode, "tcp")) snprintf(svc, sizeof svc, "tcp:%s", v[4]);
  else if (!strcmp(mode, "auto")) snprintf(svc, sizeof svc, "localabstract:%s", v[4]);
  else die("mode");
  int port = atoi(v[1]), s;
  if (!strcmp(mode, "auto")) {
    if (c < 8) die("usage");
    s = adb_try(port, v[2], svc);
    if (s < 0) {                               /* nothing listens: start it, then retry once */
      char cmd[700]; snprintf(cmd, sizeof cmd, "exec:%s start abs %s /data/local/tmp/acs/secret 600", v[7], v[4]);
      int e = adb_open(port, v[2], cmd); char b[256]; while (read(e, b, sizeof b) > 0) {} close(e);
      s = adb_open(port, v[2], svc);
    }
  } else s = adb_open(port, v[2], svc);
  uint8_t ns[32], hello[48]; if (rd(s, ns, 16)) die("agent closed (no nonce)");
  arc4random_buf(hello, 16); memcpy(ns + 16, hello, 16); hmac256(secret, "C", ns, 32, hello + 16);
  getprop_req(s, v[5], hello, 48);          /* auth + first request in one write */
  uint8_t proof[32], want[32]; if (rd(s, proof, 32)) die("agent closed (no proof)");
  hmac256(secret, "S", ns, 32, want); if (!ct_eq(proof, want, 32)) die("agent proof mismatch");
  print_resp(s); return 0;
}
