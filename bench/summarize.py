"""Summarize hyperfine (1.x or 2.x JSON) results in a dir into a markdown table."""
import json, pathlib, sys
d = pathlib.Path(sys.argv[1])
print(f"# {d.name}\n\n```\n" + (d / "env.txt").read_text() + "```\n\n| bench | mean ms | stddev | median | min | max | runs |\n|---|---:|---:|---:|---:|---:|---:|")
for f in sorted(d.glob("*.json")):
    r = json.loads(f.read_text())["results"][-1]  # 2.x with -S prepends a shell-calibration entry
    s = r["summary"]["time_wall_clock"] if "summary" in r else {
        "mean": r["mean"], "stddev": r.get("stddev") or 0, "median": r["median"],
        "min": r["min"], "max": r["max"], "count": len(r["times"])}
    ms = lambda k: f"{(s.get(k) or 0)*1000:.1f}"
    print(f"| {f.stem} | {ms('mean')} | {ms('stddev')} | {ms('median')} | {ms('min')} | {ms('max')} | {s['count']} |")
for f in sorted(d.glob("*.na")):
    print(f"| {f.stem} | n/a — {f.read_text().strip()[:80]} | | | | | |")
