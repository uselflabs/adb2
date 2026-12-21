"""Summarise bench/probes/signoff/screencap.sh output. Usage: python3 -I bench/probes/signoff/summarize_screencap.py <out dir>"""
import json, pathlib, statistics as st, sys

d = pathlib.Path(sys.argv[1])
pooled, rounds, bad = {}, {}, []
def samples(res):
    if "measurements" in res:
        return [m["time_wall_clock"]["value"] for m in res["measurements"]], [m.get("exit_code", 0) for m in res["measurements"]]
    return res["times"], res.get("exit_codes", [])
for f in sorted(d.glob("screencap.r*.json")):
    for res in json.loads(f.read_text())["results"]:
        kind = "stock" if res["command"].startswith("adb ") else "adb2"
        t, c = samples(res)
        pooled.setdefault(kind, []).extend(x * 1000 for x in t); rounds.setdefault(kind, []).append(st.median(t) * 1000)
        if any(c): bad.append(f"{f.name}: {res['command']}")
print(f"# screencap probe, {d}\n")
print((d / "cmp.txt").read_text().splitlines()[-2] if (d / "cmp.txt").exists() else "no cmp.txt")
print("\n| `exec-out screencap -p` | pooled median ms | per-round median range | mean | sd/mean | n |\n|---|---:|---:|---:|---:|---:|")
for k in ("stock", "adb2"):
    xs = pooled.get(k, [])
    if xs:
        print(f"| {k} | {st.median(xs):.1f} | {min(rounds[k]):.1f}-{max(rounds[k]):.1f} | {st.mean(xs):.1f} | {st.pstdev(xs)/st.mean(xs):.0%} | {len(xs)} |")
if pooled.get("stock") and pooled.get("adb2"):
    print(f"\nratio stock/adb2 (pooled medians): {st.median(pooled['stock'])/st.median(pooled['adb2']):.3f}x")
print("Non-zero exit codes during timing: " + ("; ".join(bad) if bad else "none"))
print("\n## Device-side floors (stock adb, device clock)\n\n| floor | median ms | min | max | n |\n|---|---:|---:|---:|---:|")
for n, label in (("noop", "`:` between the two `date` calls (calibration: subtract from the rows below)"),
                 ("png_devnull", "`screencap -p >/dev/null` (capture + PNG encode), date clock"),
                 ("raw_devnull", "`screencap >/dev/null` (capture, raw), date clock")):
    p = d / f"floor_{n}.txt"
    xs = [float(x) for x in p.read_text().split() if x.strip().lstrip("-").isdigit()] if p.exists() else []
    if xs:
        print(f"| {label} | {st.median(xs):.0f} | {min(xs):.0f} | {max(xs):.0f} | {len(xs)} |")
import re
p = d / "floor_time_builtin.txt"
if p.exists():
    for kind, label in (("png", "mksh `time screencap -p >/dev/null` (real)"), ("raw", "mksh `time screencap >/dev/null` (real)")):
        xs = []
        for line in p.read_text().splitlines():
            m = re.match(rf"{kind} \s*(\d+)m([\d.]+)s real", line)
            if m:
                xs.append((int(m.group(1)) * 60 + float(m.group(2))) * 1000)
        if xs:
            print(f"| {label} | {st.median(xs):.0f} | {min(xs):.0f} | {max(xs):.0f} | {len(xs)} |")
p = d / "transfer_cat_png.json"
if p.exists():
    t, _ = samples(json.loads(p.read_text())["results"][0])
    print(f"| `exec-out cat` of a saved PNG (host wall, transfer + one round trip) | {st.median(t)*1000:.0f} | {min(t)*1000:.0f} | {max(t)*1000:.0f} | {len(t)} |")
if (d / "sizes.txt").exists():
    print("\n" + (d / "sizes.txt").read_text().strip())
