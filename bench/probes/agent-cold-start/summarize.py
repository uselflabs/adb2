"""Per mechanism: median of the per-round medians of wall time; stock/mechanism and
exec_getprop/mechanism (>1 = faster). Reads hyperfine 2.x JSON (round*.json, miss*.json)."""
import json, pathlib, statistics, sys
d = pathlib.Path(sys.argv[1]); per = {}
for f in sorted(d.glob("round*.json")) + sorted(d.glob("miss*.json")):
    for r in json.load(open(f))["results"]:
        ts = [m["time_wall_clock"]["value"] for m in r["measurements"]]
        per.setdefault(r["name"], []).append(statistics.median(ts))
med = {k: statistics.median(v) for k, v in per.items()}
st, ex = med["stock_shell_getprop"], med["exec_getprop"]
print("| mechanism | median (ms) | per-round medians (ms) | stock / x | exec_getprop / x |\n|---|---:|---|---:|---:|")
for k, v in per.items():
    print(f"| {k} | {med[k]*1000:.2f} | {', '.join(f'{x*1000:.1f}' for x in v)} | {st/med[k]:.2f}x | {ex/med[k]:.2f}x |")
