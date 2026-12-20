"""Bulk-transfer probe (emulator). Three experiments, each verified on the device
by content hash before its timings count, all routes interleaved per round.
  small  : 1000 x 4 KiB tree. stock `adb push` vs raw pipelined sync v1 (one
           connection, acks read at the end) vs a tar stream into one `exec:tar -x`.
  skip   : tree already on the device. stock `adb push --sync` vs one `exec:`
           listing (size+mtime) vs one `exec:` md5sum listing (what an agent
           hash-skip costs). All three must conclude "nothing to send".
  big    : stock push/pull of real payloads with -Z (none), default, -z lz4, -z zstd.
Usage: python3 -I bulk_probe.py SERIAL PORT ROUNDS FIXTURE_DIR OUT_DIR [small,skip,big]"""
import hashlib, io, json, os, socket, statistics, struct, subprocess, sys, tarfile, time
SERIAL, PORT, ROUNDS, FIX, OUT = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5]
WHICH = (sys.argv[6] if len(sys.argv) > 6 else "small,skip,big").split(",")
ENV = dict(os.environ, ANDROID_ADB_SERVER_PORT=str(PORT))
DEV = "/data/local/tmp/adb2-bulk"

def req(s, q):
    b = q.encode() if isinstance(q, str) else q; s.sendall(b"%04x" % len(b) + b)
    if s.recv(4, socket.MSG_WAITALL) != b"OKAY":
        n = int(s.recv(4, socket.MSG_WAITALL), 16); raise RuntimeError(s.recv(n).decode())
def open_svc(svc):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=120); s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    req(s, f"host:tport:serial:{SERIAL}"); s.recv(8, socket.MSG_WAITALL); req(s, svc); return s
def read_all(s):
    out = bytearray()
    while (c := s.recv(1 << 20)): out += c
    s.close(); return bytes(out)
def sh(cmd): return read_all(open_svc(f"exec:{cmd}"))
def adb(*a): return subprocess.run(["adb", "-s", SERIAL, *a], capture_output=True, env=ENV, check=True, timeout=300).stdout

# ---------- fixtures ----------
SMALL = os.path.join(FIX, "small")
def small_files():
    return sorted(os.path.join(dp, f) for dp, _, fs in os.walk(SMALL) for f in fs)
def make_small():
    if os.path.isdir(SMALL): return
    for i in range(1000):
        d = os.path.join(SMALL, f"d{i // 100:02d}"); os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, f"f{i:04d}.bin"), "wb") as f: f.write(os.urandom(4096))
def tree_digest_host(root):
    h = hashlib.md5()
    for p in small_files():
        rel = os.path.relpath(p, root); h.update(f"{hashlib.md5(open(p,'rb').read()).hexdigest()}  ./{rel}\n".encode())
    return h.hexdigest()
def tree_digest_dev(d):
    return sh(f"cd {d} && find . -type f | sort | xargs md5sum | md5sum").split()[0].decode()
def tree_meta_dev(d):  # mode + mtime (seconds) per file, to compare routes against stock
    return sh(f"cd {d} && find . -type f | sort | xargs stat -c '%a %Y %n'")

# ---------- routes: small tree ----------
def r_stock_push(dst): adb("push", SMALL, dst)
def r_sync_pipelined(dst):
    s = open_svc("sync:"); n = 0
    for p in small_files():
        rel = os.path.relpath(p, SMALL); st = os.stat(p); data = open(p, "rb").read()
        spec = f"{dst}/{rel},{0o100644}".encode()
        s.sendall(b"SEND" + struct.pack("<I", len(spec)) + spec + b"DATA" + struct.pack("<I", len(data)) + data
                  + b"DONE" + struct.pack("<I", int(st.st_mtime))); n += 1
    for _ in range(n):
        hdr = s.recv(8, socket.MSG_WAITALL)
        if hdr[:4] != b"OKAY":
            ln = struct.unpack("<I", hdr[4:])[0]; raise RuntimeError(s.recv(ln, socket.MSG_WAITALL))
    s.sendall(b"QUIT" + b"\0" * 4); s.close()
def tar_bytes():
    bio = io.BytesIO()
    with tarfile.open(fileobj=bio, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for p in small_files():
            ti = t.gettarinfo(p, arcname=os.path.relpath(p, SMALL)); ti.uid = ti.gid = 0; ti.uname = ti.gname = ""
            ti.mode = 0o666  # [M] adbd writes pushed files as 0666 for the shell uid whatever mode the host sends
            with open(p, "rb") as f: t.addfile(ti, f)
    return bio.getvalue()
TAR = None
def r_tar_exec(dst):
    # exec: has no stdin EOF through the adb server, and toybox tar reads to EOF past the
    # trailer, so `head -c` bounds the stream (shell,v2 CLOSE_STDIN would also work).
    s = open_svc(f"exec:mkdir -p {dst} && head -c {len(TAR)} | tar -xf - -C {dst} -o && echo ok"); s.sendall(TAR)
    out = read_all(s)
    if not out.endswith(b"ok\n"): raise RuntimeError(out)

def shell_v2_stdin(cmd, payload, chunk=65536):
    """shell,v2 with stdin: shell_protocol.h ids 0 stdin, 4 close-stdin; returns (stdout, exit)."""
    s = open_svc(f"shell,v2,raw:{cmd}")
    for i in range(0, len(payload), chunk):
        c = payload[i:i+chunk]; s.sendall(b"\0" + struct.pack("<I", len(c)) + c)
    s.sendall(b"\4" + struct.pack("<I", 0))
    buf = read_all(s); out = bytearray(); code = None; i = 0
    while i + 5 <= len(buf):
        pid, ln = buf[i], struct.unpack_from("<I", buf, i + 1)[0]
        if pid == 1: out += buf[i+5:i+5+ln]
        elif pid == 3: code = buf[i+5]
        i += 5 + ln
    return bytes(out), code
def r_tar_shell_v2(dst):  # same tar stream, but over shell,v2 (socketpair, CLOSE_STDIN gives tar its EOF)
    out, code = shell_v2_stdin(f"mkdir -p {dst} && tar -xf - -C {dst} -o", TAR)
    if code != 0: raise RuntimeError(out)

# ---------- routes: raw single-stream transfer (which adbd service moves bytes fastest?) ----------
def sync_recv(path):
    s = open_svc("sync:"); b = path.encode(); s.sendall(b"RECV" + struct.pack("<I", len(b)) + b); out = bytearray()
    while True:
        hdr = s.recv(8, socket.MSG_WAITALL); ln = struct.unpack("<I", hdr[4:])[0]
        if hdr[:4] == b"DATA": out += s.recv(ln, socket.MSG_WAITALL)
        elif hdr[:4] == b"DONE": break
        else: raise RuntimeError(hdr + s.recv(ln, socket.MSG_WAITALL))
    s.sendall(b"QUIT" + b"\0" * 4); s.close(); return bytes(out)
def sync_send(path, data, mtime=1700000000):
    s = open_svc("sync:"); spec = f"{path},{0o100644}".encode(); s.sendall(b"SEND" + struct.pack("<I", len(spec)) + spec)
    for i in range(0, len(data), 65536):  # SYNC_DATA_MAX (file_sync_protocol.h)
        c = data[i:i+65536]; s.sendall(b"DATA" + struct.pack("<I", len(c)) + c)
    s.sendall(b"DONE" + struct.pack("<I", mtime)); hdr = s.recv(8, socket.MSG_WAITALL)
    if hdr[:4] != b"OKAY": raise RuntimeError(hdr)
    s.sendall(b"QUIT" + b"\0" * 4); s.close()
def shell_v2_out(cmd):
    buf = read_all(open_svc(f"shell,v2,raw:{cmd}")); out = bytearray(); i = 0
    while i + 5 <= len(buf):
        pid, ln = buf[i], struct.unpack_from("<I", buf, i + 1)[0]
        if pid == 1: out += buf[i+5:i+5+ln]
        i += 5 + ln
    return bytes(out)

# ---------- routes: skip unchanged ----------
def r_stock_push_sync(dst):  # dst is the parent: `push small parent/` targets parent/small (cp semantics)
    p = subprocess.run(["adb", "-s", SERIAL, "push", "--sync", SMALL, dst.rsplit("/", 1)[0] + "/"], capture_output=True, env=ENV, check=True)
    if b": 0 files pushed, 1000 skipped" not in p.stdout + p.stderr: raise RuntimeError(p.stdout + p.stderr)
HOST_META = None
def r_list_meta(dst):  # one exec: returns size+mtime for every file; host decides nothing changed
    lines = sh(f"cd {dst} && find . -type f -exec stat -c '%s %Y %n' {{}} +").decode().splitlines()
    dev = {l.split(" ", 2)[2]: tuple(map(int, l.split(" ", 2)[:2])) for l in lines}
    if dev != HOST_META: raise RuntimeError("meta differs")
HOST_MD5 = None
def r_list_md5(dst):
    lines = sh(f"cd {dst} && find . -type f -exec md5sum {{}} +").decode().splitlines()
    if {l.split("  ", 1)[1]: l.split("  ", 1)[0] for l in lines} != HOST_MD5: raise RuntimeError("md5 differs")

def run_interleaved(routes, prep=None):
    times = {n: [] for n, _ in routes}
    for _ in range(ROUNDS):
        for n, fn in routes:
            dst = prep(n) if prep else f"{DEV}/tree"
            t = time.perf_counter(); fn(dst); times[n].append((time.perf_counter() - t) * 1000)
    return {n: {"median_ms": round(statistics.median(v), 1), "min_ms": round(min(v), 1),
                "mean_ms": round(statistics.mean(v), 1), "stdev_ms": round(statistics.stdev(v), 1) if len(v) > 1 else 0,
                "n": len(v)} for n, v in times.items()}

os.makedirs(OUT, exist_ok=True); report = {}
sh(f"rm -rf {DEV}; mkdir -p {DEV}")
if "small" in WHICH or "skip" in WHICH:
    make_small(); TAR = tar_bytes(); want = tree_digest_host(SMALL)
    routes = [("stock adb push", r_stock_push), ("raw sync v1 pipelined", r_sync_pipelined), ("tar over exec:", r_tar_exec),
              ("tar over shell,v2 stdin", r_tar_shell_v2)]
    ver = {}
    for n, fn in routes:
        d = f"{DEV}/v_{abs(hash(n))}"; sh(f"rm -rf {d}"); fn(d); ver[n] = {"digest_ok": tree_digest_dev(d) == want, "meta": tree_meta_dev(d)}
    base_meta = ver["stock adb push"]["meta"]
    report["small_verify"] = {n: {"content_same": v["digest_ok"], "mode_mtime_same_as_stock": v["meta"] == base_meta} for n, v in ver.items()}
    print("small verify:", report["small_verify"])
if "small" in WHICH:
    ok = [(n, fn) for n, fn in routes if report["small_verify"][n]["content_same"]]
    def prep(n): d = f"{DEV}/t"; sh(f"rm -rf {d}"); return d
    report["small"] = run_interleaved(ok, prep); print(json.dumps(report["small"], indent=1))
if "skip" in WHICH:
    d = f"{DEV}/skip/small"; sh(f"rm -rf {DEV}/skip; mkdir -p {DEV}/skip"); adb("push", SMALL, f"{DEV}/skip/")
    HOST_META = {"./" + os.path.relpath(p, SMALL): (os.stat(p).st_size, int(os.stat(p).st_mtime)) for p in small_files()}
    HOST_MD5 = {"./" + os.path.relpath(p, SMALL): hashlib.md5(open(p, "rb").read()).hexdigest() for p in small_files()}
    routes = [("stock adb push --sync", r_stock_push_sync), ("exec: size+mtime listing", r_list_meta), ("exec: md5sum listing", r_list_md5)]
    for n, fn in routes: fn(d)  # each raises unless it concludes "all 1000 unchanged"
    report["skip"] = run_interleaved(routes, lambda n: d); print(json.dumps(report["skip"], indent=1))
if "stream" in WHICH:
    src = os.path.join(FIX, "rand100.bin"); data = open(src, "rb").read(); md5 = hashlib.md5(data).hexdigest()
    dst = f"{DEV}/stream.bin"; adb("push", "-Z", src, dst); pulled = os.path.join(OUT, "pulled.tmp")
    def chk(b):
        if hashlib.md5(b).hexdigest() != md5: raise RuntimeError("pull bytes differ")
    def dev_ok():
        if sh(f"md5sum {dst}").split()[0].decode() != md5: raise RuntimeError("push bytes differ")
    pulls = [
      ("pull: stock adb pull -Z", lambda _d: (adb("pull", "-Z", dst, pulled), chk(open(pulled, "rb").read()))),
      ("pull: raw sync RECV v1", lambda _d: chk(sync_recv(dst))),
      ("pull: raw exec:cat (= exec-out)", lambda _d: chk(read_all(open_svc(f"exec:cat {dst}")))),
      ("pull: raw shell,v2:cat", lambda _d: chk(shell_v2_out(f"cat {dst}"))),
    ]
    pushes = [
      ("push: stock adb push -Z", lambda _d: (adb("push", "-Z", src, dst), dev_ok())),
      ("push: raw sync SEND v1", lambda _d: (sync_send(dst, data), dev_ok())),
      ("push: raw shell,v2 stdin > file", lambda _d: (shell_v2_stdin(f"cat > {dst}", data), dev_ok())),
      ("push: raw exec: stdin (head -c) > file", lambda _d: (read_all(_exec_push(dst, data)), dev_ok())),
    ]
    def _exec_push(d, b):
        s = open_svc(f"exec:head -c {len(b)} > {d}"); s.sendall(b); return s
    for n, fn in pulls + pushes: fn(None)  # verify: each raises on mismatched bytes
    # timed bodies move the bytes only; content was verified above and the push target is re-checked at the end
    raw_pulls = [
      ("pull: stock adb pull -Z", lambda _d: adb("pull", "-Z", dst, pulled)),
      ("pull: raw sync RECV v1", lambda _d: sync_recv(dst)),
      ("pull: raw exec:cat (= exec-out)", lambda _d: read_all(open_svc(f"exec:cat {dst}"))),
      ("pull: raw shell,v2:cat", lambda _d: shell_v2_out(f"cat {dst}")),
    ]
    tp = run_interleaved(raw_pulls, lambda n: None)
    tpush = {}
    for n, fn in pushes: tpush[n] = []
    for _ in range(ROUNDS):
        for n, _f in pushes:
            t = time.perf_counter()
            if "stock" in n: adb("push", "-Z", src, dst)
            elif "sync" in n: sync_send(dst, data)
            elif "shell,v2" in n: shell_v2_stdin(f"cat > {dst}", data)
            else: read_all(_exec_push(dst, data))
            tpush[n].append((time.perf_counter() - t) * 1000)
    tp.update({n: {"median_ms": round(statistics.median(v), 1), "min_ms": round(min(v), 1), "mean_ms": round(statistics.mean(v), 1),
                   "stdev_ms": round(statistics.stdev(v), 1) if len(v) > 1 else 0, "n": len(v)} for n, v in tpush.items()})
    dev_ok(); report["stream"] = tp; print(json.dumps(tp, indent=1))
    os.path.exists(pulled) and os.remove(pulled)
if "big" in WHICH:
    payloads = [p for p in ("rand100.bin", "apk100.bin", "text.bin") if os.path.exists(os.path.join(FIX, p))]
    modes = [("-Z", ["-Z"]), ("default", []), ("lz4", ["-z", "lz4"]), ("zstd", ["-z", "zstd"])]
    big = {}; bver = {}
    for p in payloads:
        src = os.path.join(FIX, p); md5 = hashlib.md5(open(src, "rb").read()).hexdigest(); dst = f"{DEV}/{p}"
        routes = []
        for m, fl in modes:
            routes.append((f"{p} push {m}", lambda _d, fl=fl, src=src, dst=dst: adb("push", *fl, src, dst)))
        for m, fl in modes:
            routes.append((f"{p} pull {m}", lambda _d, fl=fl, dst=dst, p=p: adb("pull", *fl, dst, os.path.join(OUT, "pulled.tmp"))))
        for n, fn in routes:  # verify each mode once
            fn(None)
            got = sh(f"md5sum {dst}").split()[0].decode() if " push " in n else hashlib.md5(open(os.path.join(OUT, "pulled.tmp"), "rb").read()).hexdigest()
            bver[n] = got == md5
        big.update(run_interleaved([(n, fn) for n, fn in routes if bver[n]], lambda n: None))
    os.path.exists(os.path.join(OUT, "pulled.tmp")) and os.remove(os.path.join(OUT, "pulled.tmp"))
    report["big_verify"] = bver; report["big"] = big; print(json.dumps(big, indent=1)); print(bver)
sh(f"rm -rf {DEV}")
json.dump(report, open(os.path.join(OUT, "bulk.json"), "w"), indent=1)
