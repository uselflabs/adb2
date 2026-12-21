#!/usr/bin/env python3
"""Per-round ratios for run.sh: hit/native, hit/stock (worst round too), and the miss trigger's
extra time over the control. Input: a result dir with round<N>.json and miss<N>.json (hyperfine)."""
import json, statistics, sys, glob, os
d = sys.argv[1]
def named(path):
    out = {}
    for r in json.load(open(path))["results"]:
        ts = r.get("times") or [(m["time_wall_clock"]["value"] if isinstance(m["time_wall_clock"], dict) else m["time_wall_clock"]) for m in r["measurements"]]
        out[r.get("name") or r["command"]] = statistics.median(ts) * 1000
    return out
rows = []
for p in sorted(glob.glob(os.path.join(d, "round*.json")), key=lambda x: int(os.path.basename(x)[5:-5])):
    m = named(p); n = os.path.basename(p)[5:-5]
    mp = os.path.join(d, f"miss{n}.json"); x = named(mp) if os.path.exists(mp) else {}
    rows.append((n, m["stock_shell_getprop"], m["adb2_shell_getprop"], m["resident_hit"], x.get("miss_trigger"), x.get("miss_control")))
print("| round | stock ms | adb2 native ms | resident hit ms | hit/native | hit/stock | miss trigger ms | miss control ms | trigger-control ms |")
print("|---|---|---|---|---|---|---|---|---|")
rn, rs, dl = [], [], []
for n, s, a, h, t, c in rows:
    rn.append(h / a); rs.append(h / s)
    delta = (t - c) if t is not None and c is not None else None
    if delta is not None: dl.append(delta)
    f = lambda v: "-" if v is None else f"{v:.2f}"
    print(f"| {n} | {s:.2f} | {a:.2f} | {h:.2f} | {h/a:.3f} | {h/s:.3f} | {f(t)} | {f(c)} | {f(delta)} |")
print()
print(f"hit/native: median of rounds {statistics.median(rn):.3f}, worst round {max(rn):.3f} (bar: median <= 0.60)")
print(f"hit/stock:  median of rounds {statistics.median(rs):.3f}, worst round {max(rs):.3f}")
if dl: print(f"background start adds (trigger - control): median {statistics.median(dl):.2f} ms, worst round {max(dl):.2f} ms (bar: <= 1 ms)")
