#!/usr/bin/env python3
"""Tables for an agent-loop result dir: per step and total medians with spread, processes, routes.
usage: python3 -I summarize.py <result dir>   (reads runs-settings.jsonl, runs-trial.jsonl)"""
import json, os, statistics as st, sys

d = sys.argv[1]
NAMES = {"stock": "stock adb", "cli": "adb2 CLI (drop-in)", "serve": "adb2 serve (cold session)",
         "warm": "adb2 serve (warm session)"}


def load(flow):
    p = os.path.join(d, f"runs-{flow}.jsonl")
    return [json.loads(l) for l in open(p)] if os.path.exists(p) else []


def ms(x):
    return x / 1e6


def spread(v):
    v = sorted(v)
    q = st.quantiles(v, n=4, method="inclusive") if len(v) > 1 else [v[0]] * 3
    return f"{st.median(v):.1f} [{v[0]:.1f}-{v[-1]:.1f}, IQR {q[0]:.1f}-{q[2]:.1f}]"


def short(v):
    v = sorted(v)
    return f"{st.median(v):.1f} ({v[0]:.0f}-{v[-1]:.0f})"


for flow in ("settings", "trial"):
    runs = load(flow)
    if not runs:
        continue
    vs = [v for v in NAMES if any(r["variant"] == v for r in runs)]
    ok = {v: [r for r in runs if r["variant"] == v and r["ok"]] for v in vs}
    bad = {v: [r for r in runs if r["variant"] == v and not r["ok"]] for v in vs}
    print(f"\n## {flow} flow\n")
    print("Runs: " + ", ".join(f"{NAMES[v]}: {len(ok[v])} valid, {len(bad[v])} invalid" for v in vs) + "\n")
    for v in vs:
        for r in bad[v]:
            print(f"- INVALID {v} round {r['round']}: {r['error']}")
    steps = [s["name"] for s in ok[vs[0]][0]["steps"]] if ok[vs[0]] else []
    print("Per-step median ms (min-max over runs); route = who served the step\n")
    print("| step | " + " | ".join(NAMES[v] for v in vs) + " | routes (stock / cli / serve) |")
    print("|---|" + "---|" * (len(vs) + 1))
    for i, name in enumerate(steps):
        cells = []
        for v in vs:
            cells.append(short([ms(r["steps"][i]["ns"]) for r in ok[v]]) if ok[v] else "-")
        def routes(v):
            if not ok.get(v):
                return "-"
            c = {}
            for r in ok[v]:
                for x in r["steps"][i]["routes"]:
                    c[x] = c.get(x, 0) + 1
            return "+".join(sorted(c))
        print(f"| {name} | " + " | ".join(cells) + f" | {routes('stock')} / {routes('cli')} / {routes('serve') if 'serve' in vs else routes('warm')} |")
    print("\nTotals (sum of timed steps, ms) and processes per run\n")
    print("| variant | total median [min-max, IQR] | vs stock (median of per-round ratios) | processes per run (median, min-max) | adb calls per run |")
    print("|---|---|---|---|---|")
    stock_by_round = {r["round"]: ms(r["total_ns"]) for r in ok.get("stock", [])}
    for v in vs:
        tot = [ms(r["total_ns"]) for r in ok[v]]
        ratios = [ms(r["total_ns"]) / stock_by_round[r["round"]] for r in ok[v] if r["round"] in stock_by_round]
        ratio = f"{st.median(ratios):.2f}x ({min(ratios):.2f}-{max(ratios):.2f})" if ratios else "-"
        pr = [r["procs"] for r in ok[v]]
        calls = [sum(s["calls"] for s in r["steps"]) for r in ok[v]]
        print(f"| {NAMES[v]} | {spread(tot)} | {ratio} | {st.median(pr):.0f} ({min(pr)}-{max(pr)}) | {st.median(calls):.0f} |")
    if flow == "trial":
        print("\nAdb overhead per trial = total minus the app-bound window (`input keyevent` + wait for marker), ms\n")
        print("| variant | overhead median [min-max, IQR] | app-bound window median | polls to marker (median) | app Displayed ms (median) |")
        print("|---|---|---|---|---|")
        for v in vs:
            f = [r["facts"] for r in ok[v]]
            print(f"| {NAMES[v]} | {spread([x['overhead_ms'] for x in f])} | {st.median([x['app_bound_ms'] for x in f]):.1f} | "
                  f"{st.median([x['polls'] for x in f]):.0f} | {st.median([x['displayed_ms'] for x in f if x['displayed_ms']]):.0f} |")
    else:
        print("\nPolls per run (median): " + ", ".join(
            f"{NAMES[v]}: launch {st.median([r['facts']['launch_polls'] for r in ok[v]]):.0f}, next {st.median([r['facts']['next_polls'] for r in ok[v]]):.0f}, home {st.median([r['facts']['home_polls'] for r in ok[v]]):.0f}" for v in vs))
