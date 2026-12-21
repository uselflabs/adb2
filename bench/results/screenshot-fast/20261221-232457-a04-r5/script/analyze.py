#!/usr/bin/env python3
"""usage: analyze.py <outdir> <shotdir> <pixcmp>. Stats from the raw rows, compare.py dirs, per-round pixcmp."""
import csv, glob, hashlib, json, os, statistics as st, subprocess, sys
out, shots, pixcmp = sys.argv[1:4]
from PIL import Image

def pc(a, b):
    r = subprocess.run([pixcmp, a, b], capture_output=True, text=True)
    return json.loads(r.stdout) if r.stdout.strip() else {"error": r.stderr.strip()[:200]}

lines = []
P = lambda s="": lines.append(s)
P("| session | candidate | n | median ms | min | max | sd/mean | load1 min-max |")
P("|---|---|---:|---:|---:|---:|---:|---|")
summ = {}
for tsvp in sorted(glob.glob(os.path.join(out, "*-warm.tsv")) + glob.glob(os.path.join(out, "*-cold.tsv"))):
    tag = os.path.basename(tsvp)[:-4]
    rows = list(csv.DictReader(open(tsvp), delimiter="\t"))
    names = list(dict.fromkeys(r["name"] for r in rows))
    by = {n: {int(r["round"]): float(r["ms"]) for r in rows if r["name"] == n} for n in names}
    loads = [float(r[k]) for r in rows for k in ("load1_before", "load1_after")]
    bad = [r for r in rows if r["note"].startswith(("UNEXPECTED", "no json")) or r["rc"] != "0"]
    s = {}
    for n in names:
        v = list(by[n].values())
        s[n] = dict(n=len(v), median=st.median(v), min=min(v), max=max(v), cv=st.pstdev(v) / st.mean(v))
        P(f"| {tag} | {n} | {len(v)} | {s[n]['median']:.1f} | {min(v):.1f} | {max(v):.1f} | {100*s[n]['cv']:.1f}% | {min(loads):.2f}-{max(loads):.2f} |")
        d = os.path.join(out, "compare", f"{tag}-{n}"); os.makedirs(d, exist_ok=True)
        json.dump({"results": [{"median": s[n]["median"] / 1000, "times": [x / 1000 for x in v]}]},
                  open(os.path.join(d, "screenshot.json"), "w"))
    rounds = sorted(by["adb2"])
    s["ratio_of_medians"] = s["stock"]["median"] / s["adb2"]["median"]
    s["median_of_round_ratios"] = st.median(by["stock"][r] / by["adb2"][r] for r in rounds)
    s["stock_drift_pct"] = 100 * (s["stock_again"]["median"] - s["stock"]["median"]) / s["stock"]["median"]
    if "pipe" in s:
        s["adb2_minus_pipe_ms"] = s["adb2"]["median"] - s["pipe"]["median"]
        s["pipe_ratio"] = s["stock"]["median"] / s["pipe"]["median"]
    s["load1"] = [min(loads), max(loads)]
    if tag.endswith("-cold"):
        rws = [r for r in rows if r["name"] == "adb2"]
        exc = [by["adb2"][r] - (by["stock"][r] + by["stock_again"][r]) / 2 for r in rounds]
        s["cold_excess_over_adjacent_stock_ms"] = dict(median=st.median(exc), min=min(exc), max=max(exc), all=[round(x, 1) for x in exc],
            over_200=sum(1 for x in exc if x > 200))
        inst = {int(r["round"]): r["agent_installed"] for r in rws}
        for k in ("True", "False"):
            e = [by["adb2"][r] - (by["stock"][r] + by["stock_again"][r]) / 2 for r in rounds if inst.get(r) == k]
            if e:
                s[f"cold_excess_installed_{k}"] = dict(n=len(e), median=st.median(e), max=max(e), over_200=sum(1 for x in e if x > 200))
        s["cold_outcome"] = dict(
            via={v: sum(1 for r in rws if r["via"] == v) for v in set(r["via"] for r in rws)},
            agent_installed_true=sum(1 for r in rws if r["agent_installed"] == "True"),
            agent_on_device_after=sum(1 for r in rws if r["agent_on_device_after"] == "True"),
            abandoned=sum(1 for r in rws if "abandoned" in r["note"]),
            install_failed=sum(1 for r in rws if "install failed" in r["note"]),
            rounds_with_part_after=[int(r["round"]) for r in rws if r["parts_after"] not in ("", "0")],
            parts_seen_before_rm=[r["parts_before_rm"] for r in rws if r["parts_before_rm"]])
    s["rows_load1_ge_8"] = sum(1 for r in rows if float(r["load1_before"]) >= 8 or float(r["load1_after"]) >= 8)
    s["rewoken_rounds"] = sorted(set(int(r["round"]) for r in rows if r["wake"]))
    s["invalid_rows"] = len(bad)
    summ[tag] = s
    # pixels: every round. adb2 counts as verified when stock==stock_again (control) and adb2 == stock
    px = []
    for r in rounds:
        f = lambda n: os.path.join(shots, f"{tag}-r{r:02d}-{n}.png")
        rec = {"round": r, "control_stock_vs_stock_again": pc(f("stock"), f("stock_again")),
               "adb2_vs_stock": pc(f("adb2"), f("stock")), "adb2_vs_stock_again": pc(f("adb2"), f("stock_again"))}
        if os.path.exists(f("pipe")):
            rec["pipe_vs_stock"] = pc(f("pipe"), f("stock"))
        rec["sha256_16"] = {n: hashlib.sha256(open(f(n), "rb").read()).hexdigest()[:16] for n in names if os.path.exists(f(n))}
        rec["bytes"] = {n: os.path.getsize(f(n)) for n in names if os.path.exists(f(n))}
        px.append(rec)
    # negative control on round 0: stock with one channel of one pixel +1 must differ from adb2
    im = Image.open(os.path.join(shots, f"{tag}-r00-stock.png")).convert("RGBA")
    r_, g, b, al = im.getpixel((0, 0)); im.putpixel((0, 0), ((r_ + 1) % 256, g, b, al))
    neg = os.path.join(shots, f"{tag}-neg.png"); im.save(neg)
    negres = pc(os.path.join(shots, f"{tag}-r00-adb2.png"), neg)
    json.dump({"rounds": px, "negative_control_r00": negres}, open(os.path.join(out, f"{tag}-pixcmp.json"), "w"), indent=1)
    ctrl_ok = [p for p in px if p["control_stock_vs_stock_again"].get("identical")]
    fail = [p["round"] for p in ctrl_ok if not (p["adb2_vs_stock"].get("identical") or p["adb2_vs_stock_again"].get("identical"))]
    anyid = sum(1 for p in px if p["adb2_vs_stock"].get("identical") or p["adb2_vs_stock_again"].get("identical"))
    s["pixels"] = dict(rounds=len(px), control_identical=len(ctrl_ok), adb2_identical_to_adjacent_stock=anyid,
                      adb2_differs_with_valid_control=fail, negative_control_diff_pixels=negres.get("diff_pixels"),
                      pipe_identical=sum(1 for p in px if p.get("pipe_vs_stock", {}).get("identical")))
json.dump(summ, open(os.path.join(out, "summary.json"), "w"), indent=1)
P()
for tag, s in summ.items():
    extra = f"; adb2 - pipe {s['adb2_minus_pipe_ms']:.1f} ms; pipe ratio {s['pipe_ratio']:.2f}x" if "pipe" in s else ""
    if "cold_outcome" in s:
        P(f"- {tag}: cold excess over adjacent stock (adb2 - mean(stock, stock_again)) {s['cold_excess_over_adjacent_stock_ms']}; outcome {s['cold_outcome']}")
    P(f"- {tag}: stock/adb2 ratio of medians {s['ratio_of_medians']:.2f}x (median of per-round ratios {s['median_of_round_ratios']:.2f}x); stock drift {s['stock_drift_pct']:+.1f}%{extra}; invalid rows {s['invalid_rows']}; pixels {s['pixels']}")
open(os.path.join(out, "stats.md"), "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
