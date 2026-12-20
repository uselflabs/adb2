/* secprobe: run inside an app's SELinux domain (run-as <debuggable pkg>) to see which agent
 * endpoints a device app can reach.  secprobe <abstract-name> <fs-path> <tcp-port> <squat-name>
 * Prints one line per endpoint: connect result (OK or errno name), and whether binding (squatting)
 * an abstract name of our choice works. */
#include <errno.h>
#include <netinet/in.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
static void res(const char *what, int r) { printf("%-28s %s\n", what, r == 0 ? "OK" : strerror(errno)); }
int main(int c, char **v) {
  if (c != 5) return 2;
  struct sockaddr_un a; socklen_t sl; int s;
  memset(&a, 0, sizeof a); a.sun_family = AF_UNIX; strncpy(a.sun_path + 1, v[1], 100);
  sl = offsetof(struct sockaddr_un, sun_path) + 1 + strlen(v[1]);
  s = socket(AF_UNIX, SOCK_STREAM, 0); res("connect abstract", connect(s, (void*)&a, sl)); close(s);
  memset(&a, 0, sizeof a); a.sun_family = AF_UNIX; strncpy(a.sun_path, v[2], 100);
  s = socket(AF_UNIX, SOCK_STREAM, 0); res("connect fs socket", connect(s, (void*)&a, sizeof a)); close(s);
  struct sockaddr_in in = {0}; in.sin_family = AF_INET; in.sin_port = htons(atoi(v[3])); in.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  s = socket(AF_INET, SOCK_STREAM, 0); res("connect tcp 127.0.0.1", connect(s, (void*)&in, sizeof in)); close(s);
  memset(&a, 0, sizeof a); a.sun_family = AF_UNIX; strncpy(a.sun_path + 1, v[4], 100);
  sl = offsetof(struct sockaddr_un, sun_path) + 1 + strlen(v[4]);
  s = socket(AF_UNIX, SOCK_STREAM, 0); res("bind (squat) abstract", bind(s, (void*)&a, sl));
  return 0;
}
