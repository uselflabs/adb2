#!/usr/bin/env python3
"""Record the exact bytes a client exchanges with an adb server (a capture of stock adb).

  capture_stock.py LISTEN_PORT SERVER_PORT OUT_DIR   # then run the client with ANDROID_ADB_SERVER_PORT=LISTEN_PORT
Writes OUT_DIR/conn<N>.c2s and OUT_DIR/conn<N>.s2c per connection, in connection order. Runs until killed.
Never point SERVER_PORT at 5037 (shared machine-wide): use a private port 5130-5199.
"""
import socket, sys, threading, os, itertools
lp, sp, out = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
assert 5130 <= sp <= 5199 and 5130 <= lp <= 5199, "use private ports 5130-5199"
os.makedirs(out, exist_ok=True)
counter = itertools.count(1)
def pump(src, dst, path):
    with open(path, "wb") as f:
        while True:
            try: b = src.recv(65536)
            except OSError: break
            if not b: break
            f.write(b); f.flush()
            try: dst.sendall(b)
            except OSError: break
    try: dst.shutdown(socket.SHUT_WR)
    except OSError: pass
def handle(c, n):
    s = socket.create_connection(("127.0.0.1", sp))
    t1 = threading.Thread(target=pump, args=(c, s, f"{out}/conn{n}.c2s")); t2 = threading.Thread(target=pump, args=(s, c, f"{out}/conn{n}.s2c"))
    t1.start(); t2.start(); t1.join(); t2.join(); c.close(); s.close()
srv = socket.socket(); srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", lp)); srv.listen(16)
while True:
    c, _ = srv.accept(); threading.Thread(target=handle, args=(c, next(counter)), daemon=True).start()
