#!/usr/bin/env python3
"""A fake adb server that only ever fails, for differential tests of error text.

  fake_adb_server.py PORT [stale]   # private port 5130-5199; runs until killed

`host:version` answers OKAY with version 0x0029 (what stock 1.0.41 expects), so the client goes on
to select a device. Any `host:tport:` / `host:transport-id:` / `host-*:features` request then gets
FAIL with the message the real server (transport.cpp:1049-1071 at android-17.0.0_r2) gives for a
device in that state, chosen by the serial in the request: `unauth-dev`, `offline-dev`,
`connecting-dev`, `authorizing-dev`. Any other request gets FAIL "unknown host service".

With `stale` it plays a server of the previous version: `host:version` answers 0x0028 and `host:kill`
answers OKAY and exits, freeing the port so the client's restart (client/adb_client.cpp:308-333) can
start a real server there. Used to prove that adb2 hands such a server to stock.
"""
import os
import socket, sys, threading
port = int(sys.argv[1])
STALE = len(sys.argv) > 2 and sys.argv[2] == "stale"
assert 5130 <= port <= 5199, "use a private port 5130-5199"
MSG = {
    b"unauth-dev": b"device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set\n"
                   b"Try 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.",
    b"offline-dev": b"device offline",
    b"connecting-dev": b"device still connecting",
    b"authorizing-dev": b"device still authorizing",
}
def recv_exact(c, n):
    b = b""
    while len(b) < n:
        d = c.recv(n - len(b))
        if not d: return None
        b += d
    return b
def fail(c, m): c.sendall(b"FAIL%04x" % len(m) + m)
def handle(c):
    try:
        while True:
            h = recv_exact(c, 4)
            if h is None: return
            req = recv_exact(c, int(h, 16))
            if req is None: return
            if req == b"host:version":
                # like the real server, close after a host service: the client waits for that
                # (ReadOrderlyShutdown, client/adb_client.cpp:__adb_check_server_version)
                c.sendall(b"OKAY00040028" if STALE else b"OKAY00040029"); return
            if STALE and req == b"host:kill":
                c.sendall(b"OKAY"); c.close(); os._exit(0)
            if req.startswith((b"host:tport:", b"host:transport-id:")) or req.endswith(b":features"):
                for k, m in MSG.items():
                    if k in req: fail(c, m); break
                else: fail(c, b"device not found")
                return
            fail(c, b"unknown host service"); return
    finally:
        c.close()
srv = socket.socket(); srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", port)); srv.listen(16)
while True:
    c, _ = srv.accept(); threading.Thread(target=handle, args=(c,), daemon=True).start()
