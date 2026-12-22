#!/usr/bin/env python3
"""Probe client of the ui helper over `adb forward tcp:N localabstract:<name>` (slice 1, #73).
Independent of the Rust client: it speaks the wire format of docs/agent-protocol.md straight from
hmac/struct, so it doubles as a cross-check.
usage: client.py PORT SECRET_FILE dump [IDLE_MS] | release | dump-n N IDLE_MS | shot
(shot: capture op 0x30, the PNG on stdout; exit 1 with the error text on stderr)
"""
import hashlib, hmac, os, socket, struct, sys, time

H = lambda k, *p: hmac.new(k, b"".join(p), hashlib.sha256).digest()


def readn(s, n):
    b = b""
    while len(b) < n:
        c = s.recv(n - len(b))
        if not c:
            raise EOFError("closed")
        b += c
    return b


class Conn:
    def __init__(self, port, secret):
        self.s = socket.create_connection(("127.0.0.1", port))
        self.s.settimeout(60)  # a hung helper must not hang the probe
        g = readn(self.s, 22)
        assert g[:4] == b"A2AL", g
        ns = g[6:]
        nc = os.urandom(16)
        self.s.sendall(nc + H(secret, b"adb2-c", ns, nc))
        n = struct.unpack("<H", readn(self.s, 2))[0]
        hello = readn(self.s, n)
        proof = readn(self.s, 32)
        assert hmac.compare_digest(proof, H(secret, b"adb2-s", ns, nc, hello)), "server proof"
        self.hello = hello
        self.k1, self.k2 = H(secret, b"adb2-k1", ns, nc), H(secret, b"adb2-k2", ns, nc)
        self.sc = self.rc = 0

    def call(self, kind, payload=b"", rid=1):
        f = struct.pack("<IBI", len(payload) + 5, kind, rid) + payload
        self.s.sendall(f + H(self.k1, struct.pack("<Q", self.sc), f))
        self.sc += 1
        head = readn(self.s, 4)
        ln = struct.unpack("<I", head)[0]
        body = readn(self.s, ln)
        tag = readn(self.s, 32)
        assert hmac.compare_digest(tag, H(self.k2, struct.pack("<Q", self.rc), head + body)), "mac"
        self.rc += 1
        return body[0], body[5:]


if __name__ == "__main__":
    port, sf, cmd = int(sys.argv[1]), open(sys.argv[2], "rb").read(), sys.argv[3]
    c = Conn(port, sf)
    if cmd == "dump":
        t = time.time()
        st, p = c.call(0x20, struct.pack("<I", int(sys.argv[4]) if len(sys.argv) > 4 else 1000))
        sys.stderr.write("status %d %d bytes %.1f ms\n" % (st, len(p), (time.time() - t) * 1000))
        sys.stdout.buffer.write(p)
    elif cmd == "dump-n":
        ts = []
        for i in range(int(sys.argv[4])):
            t = time.time()
            st, p = c.call(0x20, struct.pack("<I", int(sys.argv[5])), rid=i + 1)
            ts.append((time.time() - t) * 1000)
        ts.sort()
        print("n=%d median %.2f ms min %.2f max %.2f status %d" % (len(ts), ts[len(ts) // 2], ts[0], ts[-1], st))
    elif cmd == "shot":
        t = time.time()
        st, p = c.call(0x30)
        sys.stderr.write("status %d %d bytes %.1f ms\n" % (st, len(p), (time.time() - t) * 1000))
        if st != 0 or not p.startswith(b"\x89PNG\r\n\x1a\n"):
            sys.exit("shot failed: %r" % p[:200])
        sys.stdout.buffer.write(p)
    elif cmd == "release":
        st, p = c.call(0x21)
        print("release status", st)
