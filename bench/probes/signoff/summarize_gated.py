"""Summarise bench/probes/signoff/gated_rounds.sh: pooled median per workload over KEPT rounds only (*.t<N>.json; the
*.json.dirty files of discarded rounds are ignored), per-round median range, ratio stock/adb2, sd/mean, exit codes.
Usage: python3 -I bench/probes/signoff/summarize_gated.py <out dir>"""
import json, pathlib, statistics as st, sys

d = pathlib.Path(sys.argv[1])
pooled, rounds, bad = {}, {}, []
for f in sorted(d.glob("*.t*.json")):
    name = f.name.split(".t")[0]
    for res in json.loads(f.read_text())["results"]:
        if res["command"] == "bash":  # hyperfine -S bash calibration entry
            continue
        kind = "stock" if res["command"].startswith("adb ") or res["command"].startswith("for i in $(seq 50); do adb ") else "adb2"
        t = [m["time_wall_clock"]["value"] for m in res["measurements"]] if "measurements" in res else res["times"]
        c = [m.get("exit_code", 0) for m in res["measurements"]] if "measurements" in res else res.get("exit_codes", [])
        pooled.setdefault((name, kind), []).extend(x * 1000 for x in t)
        rounds.setdefault((name, kind), []).append(st.median(t) * 1000)
        if any(c):
            bad.append(f"{f.name}: {res['command']}")
print(f"# gated rounds, {d}\n")
print((d / "rounds.txt").read_text().strip().splitlines()[-1] if (d / "rounds.txt").exists() else "")
print("\n| workload | stock median ms [round range] (n) | adb2 median ms [round range] (n) | ratio stock/adb2 | sd/mean stock / adb2 |")
print("|---|---:|---:|---:|---:|")
for n in sorted({k[0] for k in pooled}):
    cell, cv = {}, {}
    for k in ("stock", "adb2"):
        xs = pooled[(n, k)]; r = rounds[(n, k)]
        cell[k] = f"{st.median(xs):.1f} [{min(r):.1f}-{max(r):.1f}] ({len(xs)})"; cv[k] = st.pstdev(xs) / st.mean(xs)
    ratio = st.median(pooled[(n, "stock")]) / st.median(pooled[(n, "adb2")])
    print(f"| {n} | {cell['stock']} | {cell['adb2']} | {ratio:.2f}x | {cv['stock']:.0%} / {cv['adb2']:.0%} |")
print("\nNon-zero exit codes during timing: " + ("; ".join(bad) if bad else "none"))
