#!/usr/bin/env python3 -I
"""perf-audit probe for PR #24 (M1/M2 spike). Python driver, one JSON line per request.
usage: audit.py <mode> <outdir> <adb2> <names-file> [n]
env: ANDROID_ADB_SERVER_PORT, ANDROID_SERIAL, ADB2_AGENT_DIR
modes:
  coldpush  n reps: rm agent on device (untimed), spawn serve, ping, batched getprop(1000), exit
  cold      n reps: same, agent already on device
  stockcold n reps each: `adb shell getprop`, `adb exec-out getprop` (dump all)
  warm      one serve: pipelined getprop(1000) xN, `shell getprop` (dump via shell v2) xN, raw exec:getprop socket xN
  fresh     cache test with debug.pa24.audit
  allnames  values for every name in names-file via serve, written to <outdir>/all_adb2.out
"""
import json, os, socket, subprocess, sys, time

mode, out, adb2, namesf = sys.argv[1:5]
n = int(sys.argv[5]) if len(sys.argv) > 5 else 20
names = open(namesf).read().split()
serial = os.environ["ANDROID_SERIAL"]; port = int(os.environ["ANDROID_ADB_SERVER_PORT"])
os.makedirs(out, exist_ok=True)

class Serve:
    def __init__(s):
        s.t_spawn = time.perf_counter()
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
        return (time.perf_counter() - s.t_spawn) * 1000

def adb(*a, **kw):
    return subprocess.run(["adb", *a], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, check=True, **kw).stdout

def stats(v):
    v = sorted(v); m = sum(v) / len(v)
    sd = (sum((x - m) ** 2 for x in v) / max(1, len(v) - 1)) ** .5
    q = lambda p: v[int((len(v) - 1) * p)]
    return f"n={len(v)} min={v[0]:.3f} p50={q(.5):.3f} p90={q(.9):.3f} p99={q(.99):.3f} max={v[-1]:.3f} mean={m:.3f} sd/mean={100*sd/m:.1f}%"

def save(name, v):
    open(f"{out}/{name}.ms", "w").write("".join(f"{x:.4f}\n" for x in v))
    print(f"{name}: {stats(v)}", flush=True)

batch = {"names": names[:1000], "timeout_ms": 60000}

if mode in ("cold", "coldpush"):
    tot, first, ping, after = [], [], [], []
    for i in range(n):
        if mode == "coldpush":
            adb("shell", "rm -f /data/local/tmp/adb2-agent-*")
        t0 = time.perf_counter()
        s = Serve()
        tp, r = s.call("ping", {})
        tf, r = s.call("getprop", batch)
        t1 = time.perf_counter()
        assert r["result"]["via"] == "agent" and len(r["result"]["values"]) == 1000, str(r)[:300]
        tw, _ = s.call("getprop", batch)
        s.close()
        tot.append((t1 - t0) * 1000); first.append(tf); ping.append((s.t_spawn and tp)); after.append(tw)
    save(f"{mode}_spawn_to_first_batch_total", tot)
    save(f"{mode}_spawn_to_ping", [t - f for t, f in zip(tot, first)])
    save(f"{mode}_first_batch_request", first)
    save(f"{mode}_second_batch_request", after)

elif mode == "stockcold":
    for label, args in (("stock_shell_getprop_dumpall", ["shell", "getprop"]), ("stock_execout_getprop_dumpall", ["exec-out", "getprop"])):
        v = []; parse = []
        for i in range(n):
            t = time.perf_counter(); o = adb(*args); v.append((time.perf_counter() - t) * 1000)
            t = time.perf_counter()
            d = {}
            for ln in o.split(b"\n"):
                if ln.startswith(b"[") and b"]: [" in ln:
                    k, _, val = ln.partition(b"]: [")
                    d[k[1:]] = val
            parse.append((time.perf_counter() - t) * 1000)
        save(label, v); save(label + "_python_parse", parse)
        print(f"  {label}: {len(o)} bytes, {len(d)} props parsed")

elif mode == "warm":
    s = Serve(); s.call("ping", {}); s.call("getprop", batch)
    for _ in range(30): s.call("getprop", batch)
    v = []
    for _ in range(n):
        t, r = s.call("getprop", batch); assert r["result"]["via"] == "agent"; v.append(t)
    save("warm_serve_getprop_1000_one_request", v)
    v = []
    for _ in range(10): s.call("shell", {"command": "getprop"})
    for _ in range(n):
        t, r = s.call("shell", {"command": "getprop"}); assert r["result"]["exit"] == 0; v.append(t)
    print("  shell getprop bytes:", len(r["result"]["stdout"]))
    save("warm_serve_shell_v2_getprop_dumpall", v)
    s.close()
    def raw():
        c = socket.create_connection(("127.0.0.1", port))
        def req(q):
            c.sendall(b"%04x" % len(q) + q); st = c.recv(4); assert st == b"OKAY", st
        req(f"host:transport:{serial}".encode()); req(b"exec:getprop")
        buf = bytearray()
        while True:
            b = c.recv(65536)
            if not b: break
            buf += b
        c.close(); return buf
    for _ in range(5): raw()
    v = []
    for _ in range(n):
        t = time.perf_counter(); b = raw(); v.append((time.perf_counter() - t) * 1000)
    print("  raw exec:getprop bytes:", len(b))
    save("warm_raw_socket_exec_getprop_dumpall_python", v)

elif mode == "fresh":
    P = "debug.pa24.audit"
    s = Serve(); log = []
    def rd(tag):
        _, a = s.call("agent.getprop", {"name": P})
        _, b = s.call("getprop", {"names": [P, "ro.build.id", P]})
        log.append(f"{tag}: single={a['result']!r} batch={b['result']!r}")
    rd("before (unset or prior)")
    for val in ("one", "two", "three-" + str(time.time_ns())):
        adb("shell", f"setprop {P} {val}")
        stock = adb("shell", f"getprop {P}").decode().strip()
        rd(f"after setprop {val} (stock reads {stock!r})")
    adb("shell", f"setprop {P} ''")
    rd("after reset to empty")
    s.close()
    open(f"{out}/fresh.txt", "w").write("\n".join(log) + "\n"); print("\n".join(log))

elif mode == "allnames":
    s = Serve()
    _, r = s.call("getprop", {"names": names, "timeout_ms": 120000})
    s.close()
    assert r["result"]["via"] == "agent", str(r)[:200]
    open(f"{out}/all_adb2.out", "wb").write("".join(x + "\n" for x in r["result"]["values"]).encode())
    print("allnames:", len(r["result"]["values"]), "values")

elif mode == "warmall":  # same information both sides: every name vs dump-all, one serve process, interleaved
    s = Serve(); s.call("ping", {})
    allp = {"names": names, "timeout_ms": 60000}
    for _ in range(20): s.call("getprop", allp); s.call("shell", {"command": "getprop"})
    a, d = [], []
    for _ in range(n):
        t, r = s.call("getprop", allp); assert r["result"]["via"] == "agent" and len(r["result"]["values"]) == len(names); a.append(t)
        t, r = s.call("shell", {"command": "getprop"}); assert r["result"]["exit"] == 0; d.append(t)
    s.close()
    save(f"warmall_serve_getprop_{len(names)}_names_one_request", a)
    save("warmall_serve_shell_v2_getprop_dumpall", d)
