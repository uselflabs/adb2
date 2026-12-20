/* tportcache: answer a read-only property from a HOST cache, valid while the adb server's transport
 * id for the device is unchanged (a reboot or reconnect makes a new transport, so a new id).
 *   tportcache <adb-port> <serial> <cachefile> <prop>
 * One host-only request (host:tport:serial:<s> -> OKAY + u64 transport id). Hit: print the cached
 * value. Miss (no file, other id or other prop): the same socket is now a pipe to adbd, so run
 * exec:getprop <prop> on it, print, and store "<id> <prop> <value>" (only ro.* props, only if set). */
#include <arpa/inet.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
static int rd(int fd, void *b, size_t n) { size_t g = 0; while (g < n) { ssize_t r = read(fd, (char*)b + g, n - g); if (r <= 0) return -1; g += r; } return 0; }
static void die(const char *m) { fprintf(stderr, "tportcache: %s\n", m); exit(1); }
int main(int c, char **v) {
  if (c != 5) die("usage");
  int s = socket(AF_INET, SOCK_STREAM, 0);
  struct sockaddr_in a = {0}; a.sin_family = AF_INET; a.sin_port = htons(atoi(v[1])); a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  if (connect(s, (void*)&a, sizeof a)) die("connect adb server");
  char req[600], st[5] = {0}; uint64_t tid;
  int n = snprintf(req, sizeof req, "%04xhost:tport:serial:%s", (unsigned)(18 + strlen(v[2])), v[2]);
  if (write(s, req, n) != n || rd(s, st, 4) || strcmp(st, "OKAY") || rd(s, &tid, 8)) die("tport");
  FILE *f = fopen(v[3], "r"); uint64_t ct; char cp[256], cv[256];
  if (f && fscanf(f, "%" SCNu64 " %255s %255[^\n]", &ct, cp, cv) == 3 && ct == tid && !strcmp(cp, v[4])) { puts(cv); return 0; }
  if (f) fclose(f);
  n = snprintf(req, sizeof req, "exec:getprop %s", v[4]);
  char hdr[5]; snprintf(hdr, sizeof hdr, "%04x", n); if (write(s, hdr, 4) != 4 || write(s, req, n) != n) die("write");
  if (rd(s, st, 4) || strcmp(st, "OKAY")) die("exec refused");
  char out[300]; ssize_t g = 0, r; while (g < 299 && (r = read(s, out + g, 299 - g)) > 0) g += r; out[g] = 0;
  fwrite(out, 1, g, stdout);
  if (g > 1 && !strncmp(v[4], "ro.", 3)) { out[g - 1] = 0; FILE *w = fopen(v[3], "w"); if (w) { fprintf(w, "%" PRIu64 " %s %s\n", tid, v[4], out); fclose(w); } }
  return 0;
}
