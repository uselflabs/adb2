#!/usr/bin/env python3
"""Count the adb services one adb2 call opens: a logging TCP relay in front of the adb server.

usage: svcproxy.py <listen_port> <server_port> <logfile>. Every client connection is relayed as is;
the length-prefixed requests at its start (host:..., then the service after host:transport) are logged.
"""
import socket, sys, threading
lp, sp, log = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
lk = threading.Lock(); cid = [0]
def pump(a, b, sniff, tag):
    buf = b""; done = not sniff
    while True:
        try:
            d = a.recv(65536)
        except OSError:
            break
        if not d:
            break
        if not done:
            buf += d
            while len(buf) >= 4:
                try:
                    n = int(buf[:4], 16)
                except ValueError:
                    done = True; break
                if len(buf) < 4 + n:
                    break
                req = buf[4:4 + n].decode(errors="replace")
                with lk:
                    open(log, "a").write(f"conn {tag}: {req[:160]}\n")
                buf = buf[4 + n:]
                if not (req.startswith("host:transport") or req.startswith("host:tport") or req.startswith("host-serial:") and req.endswith(":transport")):
                    done = True; break
        try:
            b.sendall(d)
        except OSError:
            break
    for s in (a, b):
        try: s.shutdown(socket.SHUT_RDWR)
        except OSError: pass
L = socket.socket(); L.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
L.bind(("127.0.0.1", lp)); L.listen(16)
while True:
    c, _ = L.accept(); cid[0] += 1
    s = socket.create_connection(("127.0.0.1", sp))
    threading.Thread(target=pump, args=(c, s, True, cid[0]), daemon=True).start()
    threading.Thread(target=pump, args=(s, c, False, cid[0]), daemon=True).start()
