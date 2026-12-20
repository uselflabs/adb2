#!/usr/bin/env python3
"""Interleaved A/B timing runner (probe only).

The host is shared and loaded, so instead of timing each candidate in its own block (hyperfine style),
every round waits until load1 < AB_MAX_LOAD (default 5, bounded 10 min) and then runs every candidate once, in rotated order, and records wall ms plus the 1-minute loadavg.
Ratios are then computed per round against the baseline candidate, which cancels slow drift.

usage: ab.py <outdir> <rounds> <warmup> <name>=<shell command> [<name>=<shell command> ...]
The first candidate is the baseline. Writes <outdir>/ab.tsv and <outdir>/ab-summary.json and prints a table.
"""
import json
import os
import statistics
import subprocess
import sys
import time


def run(cmd):
    t = time.perf_counter()
    r = subprocess.run(["bash", "-c", cmd], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ms = (time.perf_counter() - t) * 1e3
    if r.returncode != 0:
        raise SystemExit(f"command failed rc={r.returncode}: {cmd}")
    return ms


def main():
    outdir, rounds, warmup = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    cands = [a.split("=", 1) for a in sys.argv[4:]]
    os.makedirs(outdir, exist_ok=True)
    for _ in range(warmup):
        for _, c in cands:
            run(c)
    rows = []
    max_load = float(os.environ.get("AB_MAX_LOAD", "5"))
    for r in range(rounds):
        # adb-bench rule: time only when load1 < AB_MAX_LOAD; wait (bounded) before each round.
        deadline = time.time() + 600
        while os.getloadavg()[0] >= max_load and time.time() < deadline:
            time.sleep(5)
        order = cands[r % len(cands):] + cands[:r % len(cands)]
        for name, c in order:
            ms = run(c)
            rows.append((r, name, ms, os.getloadavg()[0]))
    with open(os.path.join(outdir, "ab.tsv"), "w") as f:
        f.write("round\tname\tms\tload1\n")
        for row in rows:
            f.write(f"{row[0]}\t{row[1]}\t{row[2]:.2f}\t{row[3]:.2f}\n")
    base = cands[0][0]
    by = {n: [x[2] for x in rows if x[1] == n] for n, _ in cands}
    summary = {}
    print(f"{'candidate':28} {'median_ms':>10} {'min':>8} {'max':>8} {'ratio_vs_' + base:>16}")
    for n, c in cands:
        per_round = [by[base][i] / by[n][i] for i in range(rounds)]
        s = {"cmd": c, "median_ms": statistics.median(by[n]), "min_ms": min(by[n]), "max_ms": max(by[n]),
             "n": rounds, "speedup_vs_baseline_median_of_round_ratios": statistics.median(per_round)}
        summary[n] = s
        print(f"{n:28} {s['median_ms']:10.1f} {s['min_ms']:8.1f} {s['max_ms']:8.1f} "
              f"{s['speedup_vs_baseline_median_of_round_ratios']:15.2f}x")
    loads = [x[3] for x in rows]
    summary["_load1"] = {"min": min(loads), "max": max(loads), "median": statistics.median(loads)}
    print(f"load1 min/median/max: {min(loads):.1f}/{statistics.median(loads):.1f}/{max(loads):.1f}")
    with open(os.path.join(outdir, "ab-summary.json"), "w") as f:
        json.dump(summary, f, indent=1)


if __name__ == "__main__":
    main()
