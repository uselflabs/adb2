"""abb: vs shell: same command, compare exit status and stdout length. Usage: abb_exit_check.py PORT SERIAL"""
import socket, struct, sys
def req(s, b): s.sendall(b"%04x" % len(b) + b)
def call(svc):
    s = socket.create_connection(("127.0.0.1", int(sys.argv[1]))); req(s, b"host:tport:serial:" + sys.argv[2].encode() + b"")
    assert s.recv(4) == b"OKAY"; s.recv(8); req(s, svc); st = s.recv(4)
    if st != b"OKAY": return st, None, b""
    buf = b""; out = b""; err = b""; code = None
    while True:
        d = s.recv(65536)
        if not d: break
        buf += d
        while len(buf) >= 5:
            i, n = buf[0], struct.unpack("<I", buf[1:5])[0]
            if len(buf) < 5 + n: break
            p = buf[5:5+n]; buf = buf[5+n:]
            if i == 1: out += p
            elif i == 2: err += p
            elif i == 3: code = p[0]
    return code, len(out), err[:200]
for a in [b"package\0list\0packages", b"package\0path\0android", b"package\0bogus-sub", b"settings\0get\0global\0adb_enabled", b"activity\0get-current-user"]:
    print("abb:", a, call(b"abb:" + a))
for c in [b"pm list packages", b"pm path android", b"pm bogus-sub", b"settings get global adb_enabled", b"am get-current-user"]:
    print("sh :", c, call(b"shell,v2,raw:" + c))
