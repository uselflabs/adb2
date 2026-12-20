"""Discriminates *why* exec: is slow for bulk output: PTY or missing shell protocol?
Moves 32 MiB of zeros (PTY-safe bytes) through four adbd service variants (daemon/services.cpp
ShellService args, shell_service.cpp:832-847 turns raw+no-protocol into a raw-mode PTY):
  exec:            raw type, no protocol  -> PTY (raw mode)
  shell,raw:       raw type, no protocol  -> PTY (raw mode)    (same path as exec:)
  shell,v2,pty:    PTY type, shell protocol -> PTY, socketpair protocol hop
  shell,v2,raw:    raw type, shell protocol -> pipes/socketpair, no PTY
If the two shell-protocol variants differ by the PTY alone, the PTY is the cost.
Usage: python3 -I pty_vs_pipe.py SERIAL PORT ROUNDS OUT_JSON"""
import json, socket, statistics, sys, time
SERIAL, PORT, ROUNDS, OUT = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
N = 32 << 20
def req(s, q):
    b = q.encode(); s.sendall(b"%04x" % len(b) + b)
    assert s.recv(4, socket.MSG_WAITALL) == b"OKAY"
def drain(svc):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=120)
    req(s, f"host:tport:serial:{SERIAL}"); s.recv(8, socket.MSG_WAITALL); req(s, svc); n = 0
    while (c := s.recv(1 << 20)): n += len(c)
    s.close(); return n
cmd = f"head -c {N} /dev/zero"
routes = [("exec:", f"exec:{cmd}"), ("shell,raw:", f"shell,raw:{cmd}"),
          ("shell,v2,pty:", f"shell,v2,pty:{cmd}"), ("shell,v2,raw:", f"shell,v2,raw:{cmd}")]
for n, svc in routes:
    got = drain(svc); assert got >= N, (n, got)  # v2 adds 5-byte frame headers
t = {n: [] for n, _ in routes}
for _ in range(ROUNDS):
    for n, svc in routes:
        a = time.perf_counter(); drain(svc); t[n].append((time.perf_counter() - a) * 1000)
res = {n: {"median_ms": round(statistics.median(v), 1), "min_ms": round(min(v), 1), "MB_per_s": round(N / 1e6 / (statistics.median(v) / 1000), 1), "n": len(v)} for n, v in t.items()}
json.dump(res, open(OUT, "w"), indent=1); print(json.dumps(res, indent=1))
