#!/usr/bin/env python3
"""usage: analyze9.py <outdir> <shotdir> <pixcmp>. Stats for the round-9 cells (r9.py rows) and the warm cell (r5 runner rows),
compare.py dirs, paired excesses, helper timing, per-shot pixcmp against the adjacent stock shots."""
import csv, json, os, statistics as st, subprocess, sys
out, shots, pixcmp = sys.argv[1:4]
from PIL import Image

def pc(a, b):
    r = subprocess.run([pixcmp, a, b], capture_output=True, text=True)
    return json.loads(r.stdout) if r.stdout.strip() else {"error": r.stderr.strip()[:200]}

def desc(v):
    return dict(n=len(v), median=st.median(v), min=min(v), max=max(v), cv=st.pstdev(v) / st.mean(v)) if v else {}

def dump(tag, v):
    d = os.path.join(out, "compare", tag); os.makedirs(d, exist_ok=True)
    json.dump({"results": [{"median": st.median(v) / 1000, "times": [x / 1000 for x in v]}]}, open(os.path.join(d, "screenshot.json"), "w"))

L = []; P = L.append
summ = {}
for scene in ("home", "settings"):
    p = os.path.join(out, f"{scene}.tsv")
    if not os.path.exists(p): continue
    rows = [r for r in csv.DictReader(open(p), delimiter="\t") if int(r["round"]) >= 0]
    timed = [r for r in rows if r["cell"] in ("S0", "S1", "S2", "S3", "coldA", "coldB", "b2b", "after", "nobg1", "nobg2")]
    rounds = sorted({int(r["round"]) for r in timed})
    get = {(int(r["round"]), r["cell"]): r for r in timed}
    ms = lambda r, c: float(get[(r, c)]["ms"])
    s = {"rounds": len(rounds)}
    s["unexpected"] = [(r["round"], r["cell"], r["via"], r["fallback_reason"][:90]) for r in timed if r["check"] != "ok"]
    s["rows_load_ge_8"] = [(r["round"], r["cell"]) for r in timed if max(float(r["load1_before"]), float(r["load1_after"])) >= 8]
    loads = [float(r[k]) for r in timed for k in ("load1_before", "load1_after")]
    s["load1"] = [min(loads), max(loads)]
    cells = {}
    cells["stock"] = [ms(r, c) for r in rounds for c in ("S0", "S1", "S2", "S3")]
    cells["stock_first"] = [ms(r, "S0") for r in rounds]
    cells["stock_last"] = [ms(r, "S3") for r in rounds]
    cells["cold"] = [ms(r, c) for r in rounds for c in ("coldA", "coldB")]
    for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2"):
        cells[c] = [ms(r, c) for r in rounds]
    # warm cell from the r5 runner
    wp = os.path.join(out, f"{scene}-warm.tsv")
    wrows = list(csv.DictReader(open(wp), delimiter="\t")) if os.path.exists(wp) else []
    for n in ("stock", "adb2", "pipe", "stock_again"):
        v = [float(r["ms"]) for r in wrows if r["name"] == n]
        if v: cells[f"warm_{n}"] = v
    s["warm_invalid_rows"] = sum(1 for r in wrows if r["note"].startswith(("UNEXPECTED", "no json")) or r["rc"] != "0")
    wl = [float(r[k]) for r in wrows for k in ("load1_before", "load1_after")]
    if wl: s["warm_load1"] = [min(wl), max(wl)]
    s["cells"] = {k: desc(v) for k, v in cells.items()}
    for k, v in cells.items(): dump(f"{scene}-{k}", v)
    # paired: block position -> adjacent stocks S_pos, S_pos+1
    def adj(r, cell):
        pos = int(get[(r, cell)]["pos"]); return (ms(r, f"S{pos}") + ms(r, f"S{pos+1}")) / 2
    def pair(f):
        v = [f(r) for r in rounds]
        return dict(median=round(st.median(v), 1), min=round(min(v), 1), max=round(max(v), 1), n_pos=sum(x > 0 for x in v), n=len(v), all=[round(x, 1) for x in v])
    s["excess_over_adjacent_stock"] = {c: pair(lambda r, c=c: ms(r, c) - adj(r, c)) for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2")}
    cold_exc = [ms(r, c) - adj(r, c) for r in rounds for c in ("coldA", "coldB")]
    s["excess_cold_pooled"] = dict(median=round(st.median(cold_exc), 1), min=round(min(cold_exc), 1), max=round(max(cold_exc), 1), n_pos=sum(x > 0 for x in cold_exc), n=len(cold_exc))
    s["b2b_minus_coldA"] = pair(lambda r: ms(r, "b2b") - ms(r, "coldA"))
    s["cold_minus_nobg1"] = pair(lambda r: (ms(r, "coldA") + ms(r, "coldB")) / 2 - ms(r, "nobg1"))
    s["wall_minus_json_duration"] = {c: round(st.median(float(get[(r, c)]["ms"]) - float(get[(r, c)]["json_duration_ms"]) for r in rounds), 1) for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2")}
    hf = [float(get[(r, "coldB")]["helper_flag_ms"]) for r in rounds if get[(r, "coldB")]["helper_flag_ms"] not in ("", "none")]
    he = [float(get[(r, "coldB")]["helper_exit_ms"]) for r in rounds]
    s["helper_after_coldB"] = dict(flag_ms=desc(hf), exit_ms=desc(he), flag_missing=len(rounds) - len(hf))
    s["b2b_state"] = dict(
        helper_alive_when_coldA_returned=sum(get[(r, "coldA")]["helper_alive_after"] == "True" for r in rounds),
        record_present_when_b2b_returned=sum(int(get[(r, "b2b")]["flags_after"]) >= 2 for r in rounds),
        helper_alive_when_b2b_returned=sum(get[(r, "b2b")]["helper_alive_after"] == "True" for r in rounds),
        b2b_via={v: sum(get[(r, "b2b")]["via"] == v for r in rounds) for v in {get[(r, "b2b")]["via"] for r in rounds}},
        helper_after_b2b_exit_ms=desc([float(get[(r, "b2b")]["helper_exit_ms"]) for r in rounds]))
    s["via"] = {c: {v: sum(get[(r, c)]["via"] == v for r in rounds) for v in {get[(r, c)]["via"] for r in rounds}} for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2")}
    s["reasons"] = {c: sorted({get[(r, c)]["fallback_reason"][:120] for r in rounds}) for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2")}
    s["nobg2_installed"] = {v: sum(get[(r, "nobg2")]["agent_installed"] == v for r in rounds) for v in {get[(r, "nobg2")]["agent_installed"] for r in rounds}}
    ends = [r for r in rows if r["cell"].endswith("-end")]
    s["device_after_blocks"] = dict(agent_present={c: sum(e["agent_on_device"] == "True" for e in ends if e["cell"] == c) for c in ("A-end", "B-end", "C-end")},
                                    other_agent_files=[(e["round"], e["cell"], e["other_agent_files"]) for e in ends if e["other_agent_files"]],
                                    pre_rm_leftovers=[(r["round"], r["cell"], r["pre_rm_listing"]) for r in timed if r["pre_rm_listing"]])
    # pixels
    f = lambda r, n: os.path.join(shots, f"{scene}-r{r:02d}-{n}.png")
    px = []
    for r in rounds:
        rec = {"round": r}
        for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2"):
            pos = int(get[(r, c)]["pos"])
            a, b = pc(f(r, c), f(r, f"S{pos}")), pc(f(r, c), f(r, f"S{pos+1}"))
            rec[c] = dict(identical_to_adjacent=bool(a.get("identical") or b.get("identical")), vs_before=a, vs_after=b,
                          control=pc(f(r, f"S{pos}"), f(r, f"S{pos+1}")).get("identical"))
        px.append(rec)
    wpx = []
    for r in sorted({int(x["round"]) for x in wrows}):
        g = lambda n: os.path.join(shots, f"{scene}-warm-r{r:02d}-{n}.png")
        wpx.append(dict(round=r, adb2_vs_stock=pc(g("adb2"), g("stock")), adb2_vs_stock_again=pc(g("adb2"), g("stock_again")),
                        control=pc(g("stock"), g("stock_again")), pipe_vs_stock=pc(g("pipe"), g("stock"))))
    im = Image.open(f(rounds[0], "S0")).convert("RGBA"); q = im.getpixel((0, 0)); im.putpixel((0, 0), ((q[0] + 1) % 256,) + q[1:])
    neg = os.path.join(shots, f"{scene}-neg.png"); im.save(neg)
    negres = pc(f(rounds[0], "after"), neg)
    json.dump({"cold_rounds": px, "warm_rounds": wpx, "negative_control_after_r0_vs_S0_plus1": negres}, open(os.path.join(out, f"{scene}-pixcmp.json"), "w"), indent=1)
    s["pixels"] = {c: dict(identical_to_adjacent_stock=sum(p[c]["identical_to_adjacent"] for p in px), controls_identical=sum(bool(p[c]["control"]) for p in px), n=len(px)) for c in ("coldA", "coldB", "b2b", "after", "nobg1", "nobg2")}
    s["pixels"]["warm"] = dict(adb2_identical=sum(bool(p["adb2_vs_stock"].get("identical") or p["adb2_vs_stock_again"].get("identical")) for p in wpx),
                               pipe_identical=sum(bool(p["pipe_vs_stock"].get("identical")) for p in wpx), controls_identical=sum(bool(p["control"].get("identical")) for p in wpx), n=len(wpx))
    s["pixels"]["negative_control_diff_pixels"] = negres.get("diff_pixels")
    summ[scene] = s
    P(f"## {scene}\n\n| cell | n | median ms | min | max | sd/mean |\n|---|---:|---:|---:|---:|---:|")
    for k, d in s["cells"].items():
        P(f"| {k} | {d['n']} | {d['median']:.1f} | {d['min']:.1f} | {d['max']:.1f} | {100*d['cv']:.1f}% |")
    P("")
json.dump(summ, open(os.path.join(out, "summary.json"), "w"), indent=1)
open(os.path.join(out, "stats.md"), "w").write("\n".join(L) + "\n")
print("\n".join(L))
