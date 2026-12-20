"""Compare two result dirs by median wall time. Usage: compare.py BASE_DIR CAND_DIR [--max-drift PCT]
Prints a markdown table; with --max-drift, exits 1 if any shared bench differs by more than PCT% (use for stock-vs-stock validation)."""
import json, pathlib, sys
def medians(d):
    out = {}
    for f in pathlib.Path(d).glob("*.json"):
        r = json.loads(f.read_text())["results"][-1]
        out[f.stem] = (r["summary"]["time_wall_clock"]["median"] if "summary" in r else r["median"]) * 1000
    return out
a, b = medians(sys.argv[1]), medians(sys.argv[2])
drift = float(sys.argv[sys.argv.index("--max-drift") + 1]) if "--max-drift" in sys.argv else None
bad = []
print(f"| bench | base median ms | cand median ms | speedup (base/cand) | drift % |\n|---|---:|---:|---:|---:|")
for k in sorted(a.keys() & b.keys()):
    d = (b[k] - a[k]) / a[k] * 100
    if drift is not None and abs(d) > drift: bad.append(k)
    print(f"| {k} | {a[k]:.1f} | {b[k]:.1f} | {a[k]/b[k]:.2f}× | {d:+.1f} |")
for k in sorted(a.keys() ^ b.keys()): print(f"| {k} | {a.get(k, float('nan')):.1f} | {b.get(k, float('nan')):.1f} | n/a | n/a |")
if bad: print(f"\nDRIFT > {drift}%: {', '.join(bad)}"); sys.exit(1)
