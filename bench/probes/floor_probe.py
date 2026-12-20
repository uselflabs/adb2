"""Floor probe: speak the adb *server* protocol directly (no adb process spawn,
no host:version / features pre-flight). Measures what a persistent in-process
client could achieve per operation. Usage: python3 -I floor_probe.py SERIAL PORT"""
import socket, statistics, struct, sys, time
SERIAL, PORT = sys.argv[1], int(sys.argv[2])

def req(sock, s):
    b = s.encode(); sock.sendall(b"%04x" % len(b) + b)
    st = sock.recv(4, socket.MSG_WAITALL)
    if st != b"OKAY":
        n = int(sock.recv(4, socket.MSG_WAITALL), 16); raise RuntimeError(sock.recv(n).decode())

def open_svc(svc):
    s = socket.create_connection(("127.0.0.1", PORT)); s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    req(s, f"host:tport:serial:{SERIAL}"); s.recv(8, socket.MSG_WAITALL); req(s, svc); return s

def read_all(s):
    out = bytearray()
    while (c := s.recv(65536)): out += c
    s.close(); return bytes(out)

def shell_v2(cmd):
    s = open_svc(f"shell,v2,raw:{cmd}"); buf = read_all(s); out = bytearray(); i = 0; code = None
    while i + 5 <= len(buf):
        pid, ln = buf[i], struct.unpack_from("<I", buf, i + 1)[0]; data = buf[i+5:i+5+ln]; i += 5 + ln
        if pid == 1: out += data
        elif pid == 3: code = data[0]
    return bytes(out), code

def host_q(q):
    s = socket.create_connection(("127.0.0.1", PORT)); req(s, q)
    n = int(s.recv(4, socket.MSG_WAITALL), 16); r = s.recv(n, socket.MSG_WAITALL); s.close(); return r

def bench(name, fn, n=30):
    fn(); ts = []
    for _ in range(n):
        t = time.perf_counter(); fn(); ts.append((time.perf_counter() - t) * 1000)
    print(f"| {name} | {statistics.mean(ts):.2f} | {statistics.median(ts):.2f} | {min(ts):.2f} | {n} |")

# --- verify each probe returns the same bytes as stock adb before timing it ---
import subprocess, os
def stock(cmd):
    env = dict(os.environ, ANDROID_ADB_SERVER_PORT=str(PORT))
    return subprocess.run(["adb", "-s", SERIAL, "shell", cmd], capture_output=True, env=env, check=True).stdout
checks = [
    ("exec:true", read_all(open_svc("exec:true")), b""),
    ("shell,v2:true exit", bytes([shell_v2("true")[1]]), b"\0"),
    ("shell,v2:getprop", shell_v2("getprop ro.product.model")[0], stock("getprop ro.product.model")),
    ("abb_exec:package list packages (sorted)", b"".join(sorted(read_all(open_svc("abb_exec:package\0list\0packages")).splitlines(True))),
        b"".join(sorted(stock("pm list packages").splitlines(True)))),
    ("exec:cmd package list packages (sorted)", b"".join(sorted(read_all(open_svc("exec:cmd package list packages")).splitlines(True))),
        b"".join(sorted(stock("pm list packages").splitlines(True)))),
    ("50x getprop", shell_v2("for i in $(seq 50); do getprop ro.product.model; done")[0],
        stock("for i in $(seq 50); do getprop ro.product.model; done")),
]
print("| verification | bytes (probe) | bytes (stock adb) | result |\n|---|---:|---:|---|")
ok = True
for name, got, want in checks:
    same = got == want; ok &= same
    print(f"| {name} | {len(got)} | {len(want)} | {'SAME' if same else 'DIFF'} |")
if not ok: sys.exit("probe output differs from stock adb: timings would be meaningless")
print()
print("| probe | mean ms | median | min | runs |\n|---|---:|---:|---:|---:|")
bench("host:devices (no process spawn)", lambda: host_q("host:devices"))
bench("exec:true", lambda: read_all(open_svc("exec:true")))
bench("shell,v2:true", lambda: shell_v2("true"))
bench("shell,v2:getprop ro.product.model", lambda: shell_v2("getprop ro.product.model"))
bench("abb_exec:package list packages", lambda: read_all(open_svc("abb_exec:package\0list\0packages")))
bench("exec:cmd package list packages", lambda: read_all(open_svc("exec:cmd package list packages")))
bench("shell,v2: 50x getprop in one shell", lambda: shell_v2("for i in $(seq 50); do getprop ro.product.model; done"), 10)
# persistent shell: one shell session, many commands over stdin (pipelined round trips)
def persistent(n=50):
    s = open_svc("shell,v2,raw:sh")
    for i in range(n):
        cmd = b"getprop ro.product.model; echo __END__\n"
        s.sendall(bytes([0]) + struct.pack("<I", len(cmd)) + cmd)
        acc = b""
        while b"__END__" not in acc: acc += s.recv(65536)
    s.close()
bench("persistent sh, 50 sequential round-trips", persistent, 10)
