"""Summarise bench/probes/signoff/extra.sh output: pooled median per command over all rounds, the per-round median range,
ratios stock/adb2, the --timeout delta, and flags for non-zero exit codes or stddev > 25% of mean.
Usage: python3 -I bench/probes/signoff/summarize_extra.py <out dir>"""
import json, pathlib, re, statistics as st, sys

d = pathlib.Path(sys.argv[1])
pooled, rounds, bad = {}, {}, []
for f in sorted(d.glob("*.r*.json")):
    name = f.name.split(".r")[0]
    for res in json.loads(f.read_text())["results"]:
        cmd = res["command"]
        kind = "stock" if cmd.startswith("adb ") else ("adb2+timeout" if "--timeout" in cmd else "adb2")
        key = (name, kind)
        if "measurements" in res:  # hyperfine 2.x
            times = [m["time_wall_clock"]["value"] for m in res["measurements"]]
            codes = [m.get("exit_code", 0) for m in res["measurements"]]
        else:  # hyperfine 1.x
            times, codes = res["times"], res.get("exit_codes", [])
        pooled.setdefault(key, []).extend(t * 1000 for t in times)
        rounds.setdefault(key, []).append(st.median(times) * 1000)
        if any(c != 0 for c in codes):
            bad.append(f"{f.name}: {cmd}: non-zero exit")
print(f"# extra probes, {d}\n")
print("Pooled median over all rounds (ms), per-round median range in brackets, sd/mean of the pooled samples.\n")
print("| workload | stock | adb2 | adb2 --timeout 60000 | ratio stock/adb2 | timeout delta (ms) | noisy |")
print("|---|---:|---:|---:|---:|---:|---|")
names = sorted({k[0] for k in pooled})
for n in names:
    cells, noisy = {}, []
    for kind in ("stock", "adb2", "adb2+timeout"):
        xs = pooled.get((n, kind), [])
        if not xs:
            cells[kind] = None; continue
        med = st.median(xs); mean = st.mean(xs); sd = st.pstdev(xs)
        r = rounds[(n, kind)]
        cells[kind] = med
        cells[kind + "_t"] = f"{med:.2f} [{min(r):.2f}-{max(r):.2f}] (n={len(xs)})"
        if sd > 0.25 * mean:
            noisy.append(f"{kind} sd/mean {sd/mean:.0%}")
    ratio = cells["stock"] / cells["adb2"] if cells.get("stock") and cells.get("adb2") else None
    delta = cells["adb2+timeout"] - cells["adb2"] if cells.get("adb2+timeout") and cells.get("adb2") else None
    print(f"| {n} | {cells.get('stock_t')} | {cells.get('adb2_t')} | {cells.get('adb2+timeout_t')} | "
          f"{ratio:.2f}x | {delta:+.2f} | {', '.join(noisy) or '-'} |")
print("\nNon-zero exit codes during timing: " + ("; ".join(bad) if bad else "none"))
