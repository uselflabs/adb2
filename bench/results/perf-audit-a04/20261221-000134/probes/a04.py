#!/usr/bin/env python3 -I
"""perf-audit probe, A04 (USB 2.0) for PR #24 final code (parallel check at agent open).
usage: a04.py <mode> <outdir> <adb2> <agent-file> [n]
env: ANDROID_ADB_SERVER_PORT, ANDROID_SERIAL, ADB2_AGENT_DIR, VALUES_DIR (scratch; property values never go to outdir)
modes:
  names      write <outdir>/names.txt (property NAMES only) from one stock dump
  stock      tag=argv[6]: n x `adb shell getprop <ONE>` and n x `adb shell getprop` (dump all)
  cold       agent present: n x (spawn serve -> agent.getprop ONE), n x (spawn -> getprop 1000 names)
  coldpush   same, agent removed before each rep (untimed rm): first deploy every time
  check      raw exec: round trips (no client process): the exact agent.rs:120 check, true, id -un,
             sha256sum <agent>, stat, agent start to first HELLO byte; plus stock `adb shell '<check>'`
  warm       one serve: all names (one request) vs `shell getprop` dump interleaved; agent.getprop;
             devices; ping; shell true; agent.exec true
Every timing is ms from time.perf_counter; summary uses a TRUE median (statistics.median).
"""
import hashlib, json, os, socket, statistics, subprocess, sys, time

mode, out, adb2, agentf = sys.argv[1:5]
n = int(sys.argv[5]) if len(sys.argv) > 5 else 20
serial = os.environ["ANDROID_SERIAL"]; port = int(os.environ["ANDROID_ADB_SERVER_PORT"])
VAL = os.environ["VALUES_DIR"]
assert not os.path.abspath(VAL).startswith(os.path.abspath(out)), "VALUES_DIR must not be inside outdir"
os.makedirs(out, exist_ok=True)
ONE = "ro.build.version.sdk"
AGENT_PATH = "/data/local/tmp/adb2-agent-" + hashlib.sha256(open(agentf, "rb").read()).hexdigest()[:12]
CHECK = f"sha256sum {AGENT_PATH} 2>/dev/null; stat -c '%a %U' {AGENT_PATH} 2>/dev/null; id -un"

def names():
    return open(f"{out}/names.txt").read().split()

class Serve:
    def __init__(s):
        s.p = subprocess.Popen([adb2, "serve", "--stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        s.id = 0
    def call(s, method, params):
        s.id += 1
        line = (json.dumps({"jsonrpc": "2.0", "id": s.id, "method": method, "params": params}) + "\n").encode()
        t = time.perf_counter()
        s.p.stdin.write(line); s.p.stdin.flush()
        r = s.p.stdout.readline()
        return (time.perf_counter() - t) * 1000, json.loads(r)
    def close(s):
        s.p.stdin.close(); s.p.wait()

def adb(*a):
    return subprocess.run(["adb", *a], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, check=True).stdout

def parse_dump(o):
    d = {}
    for ln in o.decode(errors="replace").split("\n"):
        ln = ln.rstrip("\r")
        if ln.startswith("[") and "]: [" in ln:
            k, _, v = ln.partition("]: [")
            d[k[1:]] = v[:-1] if v.endswith("]") else v
    return d

def stats(v):
    m = statistics.mean(v); sd = statistics.stdev(v) if len(v) > 1 else 0
    return (f"n={len(v)} median={statistics.median(v):.3f} min={min(v):.3f} max={max(v):.3f} "
            f"mean={m:.3f} sd/mean={100*sd/m:.1f}%{' NOISY' if sd/m > .25 else ''}")

def save(name, v):
    open(f"{out}/{name}.ms", "w").write("".join(f"{x:.4f}\n" for x in v))
    line = f"{name}: {stats(v)}"
    print(line, flush=True); open(f"{out}/summary.txt", "a").write(line + "\n")

def note(s):
    print(s, flush=True); open(f"{out}/summary.txt", "a").write(s + "\n")

def raw_exec(cmd, first_byte_only=False):
    c = socket.create_connection(("127.0.0.1", port))
    def req(q):
        c.sendall(b"%04x" % len(q) + q); st = c.recv(4); assert st == b"OKAY", st
    req(f"host:transport:{serial}".encode()); req(b"exec:" + cmd.encode())
    buf = bytearray()
    while True:
        b = c.recv(65536)
        if not b: break
        buf += b
        if first_byte_only: break
    c.close(); return bytes(buf)

def timed(f):
    t = time.perf_counter(); r = f(); return (time.perf_counter() - t) * 1000, r

if mode == "names":
    d = parse_dump(adb("shell", "getprop"))
    open(f"{out}/names.txt", "w").write("".join(k + "\n" for k in sorted(d)))
    note(f"names: {len(d)} property names")

elif mode == "stock":
    tag = sys.argv[6]
    one = []; dump = []
    for _ in range(n):
        t, o1 = timed(lambda: adb("shell", f"getprop {ONE}")); one.append(t)
        t, od = timed(lambda: adb("shell", "getprop")); dump.append(t)
    save(f"stock_{tag}_shell_getprop_one", one); save(f"stock_{tag}_shell_getprop_dumpall", dump)
    open(f"{VAL}/stock_{tag}_one.out", "wb").write(o1); open(f"{VAL}/stock_{tag}_dump.out", "wb").write(od)
    note(f"  dump: {len(od)} bytes, {len(parse_dump(od))} props")

elif mode in ("cold", "coldpush"):
    ns = names(); k = ns[:1000]; assert len(k) == 1000
    one_tot, one_2nd, k_tot, k_2nd, pushed = [], [], [], [], 0
    stock = parse_dump(adb("shell", "getprop"))
    mism1 = mismk = 0
    for i in range(n):
        for which in ("one", "k"):
            if mode == "coldpush":
                adb("shell", "rm -f /data/local/tmp/adb2-agent-*")
            t0 = time.perf_counter()
            s = Serve()
            if which == "one":
                _, r = s.call("agent.getprop", {"name": ONE})
                tot = (time.perf_counter() - t0) * 1000
                assert r["result"]["via"] == "agent", str(r)[:300]
                v = r["result"].get("value", r["result"].get("values"))
                if i == 0: open(f"{VAL}/{mode}_one_result.json", "w").write(json.dumps(r))
                t2, _ = s.call("agent.getprop", {"name": ONE})
                one_tot.append(tot); one_2nd.append(t2)
            else:
                _, r = s.call("getprop", {"names": k, "timeout_ms": 60000})
                tot = (time.perf_counter() - t0) * 1000
                assert r["result"]["via"] == "agent" and len(r["result"]["values"]) == 1000, str(r)[:300]
                vals = r["result"]["values"]
                mismk += sum(1 for a, b in zip(k, vals) if stock.get(a) != b)
                t2, _ = s.call("getprop", {"names": k, "timeout_ms": 60000})
                k_tot.append(tot); k_2nd.append(t2)
            s.close()
    save(f"{mode}_one_lookup_spawn_to_answer", one_tot); save(f"{mode}_one_lookup_second_request", one_2nd)
    save(f"{mode}_1000_names_spawn_to_answer", k_tot); save(f"{mode}_1000_names_second_request", k_2nd)
    note(f"  {mode} 1000-name answers vs a stock dump taken before: {mismk} value mismatches over {n}x1000 lookups")
    note(f"  {mode} one-lookup first result saved to VALUES_DIR (not committed)")

elif mode == "check":
    present = raw_exec(f"ls {AGENT_PATH}").strip()
    note(f"agent file present: {bool(present)} ({AGENT_PATH})")
    o = raw_exec(CHECK); open(f"{VAL}/check_output.txt", "wb").write(o)
    note(f"check output lines: {len(o.splitlines())} (3 = present; content kept in scratch)")
    cases = [("raw_exec_parallel_check_exact", CHECK, False), ("raw_exec_true", "true", False),
             ("raw_exec_id_un", "id -un", False), ("raw_exec_sha256sum_agent", f"sha256sum {AGENT_PATH}", False),
             ("raw_exec_stat_agent", f"stat -c '%a %U' {AGENT_PATH}", False),
             ("raw_exec_agent_start_to_first_byte", AGENT_PATH, True)]
    for name, cmd, fb in cases:
        for _ in range(5): raw_exec(cmd, fb)
    for name, cmd, fb in cases:
        v = [timed(lambda: raw_exec(cmd, fb))[0] for _ in range(n)]
        save(name, v)
    v = [timed(lambda: adb("shell", CHECK))[0] for _ in range(n)]
    save("stock_cli_shell_parallel_check_exact", v)
    note(f"agent size bytes: {os.path.getsize(agentf)}")

elif mode == "warm":
    ns = names()
    s = Serve(); s.call("ping", {})
    allp = {"names": ns, "timeout_ms": 60000}
    for _ in range(20): s.call("getprop", allp); s.call("shell", {"command": "getprop"})
    a, d = [], []; mism = 0
    for i in range(n):
        t, r = s.call("getprop", allp); assert r["result"]["via"] == "agent" and len(r["result"]["values"]) == len(ns); a.append(t)
        t, r2 = s.call("shell", {"command": "getprop"}); assert r2["result"]["exit"] == 0; d.append(t)
        if i == n - 1:
            dump = parse_dump(r2["result"]["stdout"].encode())
            mism = sum(1 for k, v in zip(ns, r["result"]["values"]) if dump.get(k) != v)
            open(f"{VAL}/warm_all_adb2.json", "w").write(json.dumps(r["result"]["values"]))
    save(f"warm_serve_getprop_all_{len(ns)}_names_one_request", a)
    save("warm_serve_shell_v2_getprop_dumpall", d)
    note(f"  warm all-names vs dump from the same serve (last pair): {mism} of {len(ns)} values differ")
    for name, method, params, m in [("warm_agent_getprop_single", "agent.getprop", {"name": ONE}, 200),
                                    ("warm_devices", "devices", {}, 200), ("warm_ping", "ping", {}, 200),
                                    ("warm_shell_true_shell_v2", "shell", {"command": "true"}, 100),
                                    ("warm_agent_exec_true", "agent.exec", {"argv": ["true"]}, 100)]:
        for _ in range(30): s.call(method, params)
        v = []
        for _ in range(m):
            t, r = s.call(method, params); assert "result" in r, str(r)[:200]; v.append(t)
        save(name, v)
    s.close()
