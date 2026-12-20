#!/usr/bin/env python3
"""Tables for an agent-loop result dir: per step and total medians with spread, processes, routes.
usage: python3 -I summarize.py <result dir>   (reads runs-settings.jsonl, runs-trial.jsonl)
Exit 1 when a variant has fewer valid runs than the minimum (settings 10, trial 5)."""
import json
import os
import statistics as st
import sys

NAMES = {"stock": "stock adb", "cli": "adb2 CLI (drop-in)", "serve": "adb2 serve (cold session)",
         "warm": "adb2 serve (warm session)"}
MIN_RUNS = {"settings": 10, "trial": 5}


def _load(d, flow):
    p = os.path.join(d, f"runs-{flow}.jsonl")
    if not os.path.exists(p):
        return []
    with open(p) as f:
        return [json.loads(line) for line in f]


def _ms(x):
    return x / 1e6


def _med(v):
    return st.median(v) if v else float("nan")


def _spread(v):
    if not v:
        return "n/a"
    v = sorted(v)
    q = st.quantiles(v, n=4, method="inclusive") if len(v) > 1 else [v[0]] * 3
    return f"{st.median(v):.1f} [{v[0]:.1f}-{v[-1]:.1f}, IQR {q[0]:.1f}-{q[2]:.1f}]"


def _short(v):
    return f"{st.median(v):.1f} ({min(v):.0f}-{max(v):.0f})" if v else "-"


def _ratio(ok, v, key):
    """median over rounds of value(v)/value(stock) for the same round (paired), with its range."""
    base = {r["round"]: key(r) for r in ok.get("stock", [])}
    rs = [key(r) / base[r["round"]] for r in ok[v] if r["round"] in base and base[r["round"]]]
    return f"{st.median(rs):.2f}x ({min(rs):.2f}-{max(rs):.2f})" if rs else "n/a"


def render(d):
    out, problems = [], []
    p = out.append
    for flow in ("settings", "trial"):
        runs = _load(d, flow)
        if not runs:
            continue
        vs = [v for v in NAMES if any(r["variant"] == v for r in runs)]
        ok = {v: [r for r in runs if r["variant"] == v and r["ok"]] for v in vs}
        bad = {v: [r for r in runs if r["variant"] == v and not r["ok"]] for v in vs}
        p(f"\n## {flow} flow\n")
        p("Runs: " + ", ".join(f"{NAMES[v]}: {len(ok[v])} valid, {len(bad[v])} invalid" for v in vs) + "\n")
        for v in vs:
            for r in bad[v]:
                p(f"- INVALID {v} round {r['round']}: {r['error']}")
            if len(ok[v]) < MIN_RUNS[flow]:
                problems.append(f"{flow}: {v} has {len(ok[v])} valid runs, need {MIN_RUNS[flow]}")
        ref = next((v for v in vs if ok[v]), None)
        if ref is None:
            continue
        steps = [s["name"] for s in ok[ref][0]["steps"]]
        p("Per-step median ms (min-max over runs). Routes: who served the step.\n")
        p("| step | " + " | ".join(NAMES[v] for v in vs) + " | routes (" + " / ".join(vs) + ") |")
        p("|---|" + "---|" * (len(vs) + 1))
        for i, name in enumerate(steps):
            def routes(v):
                c = set()
                for r in ok[v]:
                    c.update(r["steps"][i]["routes"])
                return "+".join(sorted(c)) or "-"
            p(f"| {name} | " + " | ".join(_short([_ms(r["steps"][i]["ns"]) for r in ok[v]]) for v in vs)
              + " | " + " / ".join(routes(v) for v in vs) + " |")
        p("\nTotals: sum of the timed steps (includes device-bound work and poll sleeps)\n")
        p("| variant | total ms, median [min-max, IQR] | vs stock (paired per round) | processes per run | processes excluding polls | adb calls per run |")
        p("|---|---|---|---|---|---|")
        for v in vs:
            f = [r["facts"] for r in ok[v]]
            pr = [r["procs"] for r in ok[v]]
            prn = [r["procs"] - x.get("poll_procs", 0) for r, x in zip(ok[v], f)]
            calls = [sum(s["calls"] for s in r["steps"]) for r in ok[v]]
            p(f"| {NAMES[v]} | {_spread([_ms(r['total_ns']) for r in ok[v]])} | "
              f"{_ratio(ok, v, lambda r: r['total_ns'])} | {_med(pr):.0f} ({min(pr, default=0)}-{max(pr, default=0)}) | "
              f"{_med(prn):.0f} | {_med(calls):.0f} |")
        p("\nPoll calls (a poll is one adb call or request; the count depends on device speed)\n")
        p("| variant | polls per run (median) | per-poll-call ms (median of all calls) |")
        p("|---|---|---|")
        for v in vs:
            allp = [x for r in ok[v] for x in r["facts"].get("poll_ns", [])]
            np_ = [len(r["facts"].get("poll_ns", [])) for r in ok[v]]
            p(f"| {NAMES[v]} | {_med(np_):.0f} | {_med([_ms(x) for x in allp]):.1f} |")
        if flow == "trial":
            p("\nAdb overhead per trial = total minus the app-bound window (`input keyevent`, which blocks while the app launches, plus the wait for the marker)\n")
            p("| variant | overhead ms, median [min-max, IQR] | vs stock (paired per round) | app-bound window ms (median) | app Displayed ms (median) |")
            p("|---|---|---|---|---|")
            for v in vs:
                f = [r["facts"] for r in ok[v]]
                disp = [x["displayed_ms"] for x in f if x.get("displayed_ms") is not None]
                p(f"| {NAMES[v]} | {_spread([x['overhead_ms'] for x in f])} | "
                  f"{_ratio(ok, v, lambda r: r['facts']['overhead_ms'])} | "
                  f"{_med([x['app_bound_ms'] for x in f]):.1f} | {f'{_med(disp):.0f}' if disp else 'n/a'} |")
    return "\n".join(out) + "\n", problems


if __name__ == "__main__":
    text, problems = render(sys.argv[1])
    print(text)
    for x in problems:
        print("PROBLEM: " + x)
    sys.exit(1 if problems else 0)
