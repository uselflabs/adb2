#!/usr/bin/env python3
"""Force the INSTALL_GRACE abandon path: a relay in front of the adb server that slows only the agent push.

usage: svcthrottle.py <listen_port> <server_port> <logfile> <bytes_per_s>
Every connection is relayed unchanged, except one whose device service starts with
`shell,v2,raw:head -c` (the agent push of `deploy`). Its client-to-device bytes are read at full
speed into a queue (so the client's exit is seen at once) and sent on at <bytes_per_s>. When the
client closes, the queue is dropped and the server side is closed right away, as the adb server
does for a closed local socket. Events are logged with timestamps.
"""
import collections, socket, sys, threading, time
lp, sp, log, rate = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], int(sys.argv[4])
lk = threading.Lock()
def L(m):
    with lk:
        open(log, "a").write(f"{time.time():.3f} {m}\n")
def close(*ss):
    for s in ss:
        try: s.shutdown(socket.SHUT_RDWR)
        except OSError: pass
def down(s, c):
    while True:
        try: d = s.recv(65536)
        except OSError: break
        if not d: break
        try: c.sendall(d)
        except OSError: break
    close(s, c)
def up(c, s, cid):
    buf = b""; throttle = False; q = collections.deque(); ended = threading.Event(); sent = [0]
    def sender():
        while not ended.is_set():
            if q:
                chunk = q.popleft()
                for i in range(0, len(chunk), 1024):
                    if ended.is_set(): return
                    try: s.sendall(chunk[i:i + 1024]); sent[0] += len(chunk[i:i + 1024])
                    except OSError: return
                    time.sleep(1024 / rate)
            else:
                time.sleep(0.01)
    sniff = True
    while True:
        try: d = c.recv(65536)
        except OSError: d = b""
        if not d: break
        if sniff:
            buf += d; d = b""
            while len(buf) >= 4:
                n = int(buf[:4], 16)
                if len(buf) < 4 + n: break
                req = buf[4:4 + n].decode(errors="replace"); L(f"conn {cid}: {req[:120]}")
                s.sendall(buf[:4 + n]); buf = buf[4 + n:]
                if not (req.startswith(("host:transport", "host:tport")) or req.startswith("host-serial:") and req.endswith(":transport")):
                    sniff = False
                    throttle = req.startswith("shell,v2,raw:head -c")
                    if throttle:
                        L(f"conn {cid}: THROTTLED at {rate} B/s")
                        threading.Thread(target=sender, daemon=True).start()
                    break
            if sniff: continue
            d, buf = buf, b""
            if not d: continue
        if throttle: q.append(d)
        else:
            try: s.sendall(d)
            except OSError: break
    if throttle:
        ended.set(); L(f"conn {cid}: client closed; {sent[0]} B forwarded, {sum(map(len, q))} B dropped; closing server side")
    close(c, s)
Ls = socket.socket(); Ls.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
Ls.bind(("127.0.0.1", lp)); Ls.listen(16); cid = 0
while True:
    c, _ = Ls.accept(); cid += 1
    s = socket.create_connection(("127.0.0.1", sp))
    threading.Thread(target=up, args=(c, s, cid), daemon=True).start()
    threading.Thread(target=down, args=(s, c), daemon=True).start()
