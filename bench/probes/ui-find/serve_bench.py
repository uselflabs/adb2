#!/usr/bin/env python3 -I
"""Time `ui.dump` / `ui.find` requests inside one `adb2 serve --stdio` session and write a
hyperfine-shaped JSON (`bench/compare.py` reads it).

  serve_bench.py ADB2 SERIAL PORT METHOD VIA N OUT.json [warmup]

Request to response wall time, in seconds, with the session already open and (via agent) the helper
already connected by the warm-up requests. `via stock` is the recipe inside the same session
(shell-v2), the in-session comparator of `via agent`.
"""
import json, os, statistics, subprocess, sys, time

adb2, serial, port, method, via, n, out = sys.argv[1:8]
warm = int(sys.argv[8]) if len(sys.argv) > 8 else 3
int(port) != 5037 or sys.exit("refusing port 5037")
env = dict(os.environ, ANDROID_ADB_SERVER_PORT=port, ADB_USB="0")
for k in ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS", "ANDROID_SERIAL"):
    env.pop(k, None)
p = subprocess.Popen([adb2, "-s", serial, "serve", "--stdio"], env=env, stdin=subprocess.PIPE,
                     stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
params = {"via": via}
if method == "ui.find":
    params["text"] = os.environ["FIND_TEXT"]


def call(i):
    t0 = time.perf_counter()
    p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n").encode())
    p.stdin.flush()
    r = json.loads(p.stdout.readline())
    dt = time.perf_counter() - t0
    assert "result" in r, r
    assert r["result"]["via"] in ("agent", "shell-v2"), r["result"]["via"]
    return dt


for i in range(warm):
    call(i)
ts = [call(100 + i) for i in range(int(n))]
p.stdin.close()
p.wait(timeout=10)
res = {"command": f"serve {method} via={via}", "mean": statistics.mean(ts), "stddev": statistics.pstdev(ts),
       "median": statistics.median(ts), "min": min(ts), "max": max(ts), "times": ts}
json.dump({"results": [res]}, open(out, "w"))
print(f"{method} via={via}: median {res['median']*1000:.1f} ms  min {res['min']*1000:.1f}  max {res['max']*1000:.1f}  n={len(ts)}")
