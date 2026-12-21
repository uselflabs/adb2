#!/usr/bin/env python3
"""Per-round ratios for auto.sh (adb2 median / stock median in the same hyperfine call, so < 1 is
faster than stock) with the worst round. Input: a result dir with hit<N>.json, stale<N>.json and
norec<N>.json. Usage: auto_summary.py <dir>."""
import json, statistics as st, sys, glob, os

d = sys.argv[1]


def med(path):
    return {r["command"] if "name" not in r else r["name"]: st.median(m["time_wall_clock"]["value"] if isinstance(m["time_wall_clock"], dict) else m["time_wall_clock"] for m in r["measurements"]) * 1000
            for r in json.load(open(path))["results"]}


def rounds(prefix):
    out = []
    for p in sorted(glob.glob(os.path.join(d, prefix + "[0-9]*.json")),
                    key=lambda x: int(os.path.basename(x)[len(prefix):-5])):
        out.append((os.path.basename(p)[len(prefix):-5], med(p)))
    return out


sets = [("hit", "auto_hit", "resident hit"),
        ("stale", "cold_stale", "no resident hit, stale record (stock fallback)"),
        ("norec", "cold_norecord", "no resident hit, no record (stock fallback)")]
for prefix, name, label in sets:
    rs = rounds(prefix)
    if not rs:
        continue
    print(f"### {label}: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`\n")
    print("| round | stock ms | adb2 ms | adb2/stock |\n|---|---|---|---|")
    ratios = []
    for n, m in rs:
        r = m[name] / m["stock"]
        ratios.append(r)
        print(f"| {n} | {m['stock']:.2f} | {m[name]:.2f} | {r:.3f} |")
    s = [m["stock"] for _, m in rs]
    a = [m[name] for _, m in rs]
    print(f"\n{label}: median of per-round ratios {st.median(ratios):.3f}, worst round "
          f"{max(ratios):.3f}, best {min(ratios):.3f}; medians of round medians: stock "
          f"{st.median(s):.2f} ms, adb2 {st.median(a):.2f} ms; stock drift max/min "
          f"{max(s)/min(s):.3f}\n")
