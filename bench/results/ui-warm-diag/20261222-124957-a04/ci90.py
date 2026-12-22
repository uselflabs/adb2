"""ci90.py: append 90% intervals of the paired differences to summary.txt, from calls.tsv.

Per rep, arm and phase: the median over calls 11-30. Per rep: arm - old. Over the 12 reps: the
Hodges-Lehmann estimate (median of the Walsh averages) with the signed-rank interval, its rank from
the normal approximation, as hodges_lehmann in bench/probes/ui-helper/jarcost_audit.py.
"""
import csv, os, statistics as st

here = os.path.dirname(os.path.abspath(__file__))
rows = list(csv.DictReader(open(f"{here}/calls.tsv"), delimiter="\t"))
phases = ["spawn", "preconnect", "connect", "handshake", "dump", "exit", "total"]
reps = sorted({int(r["rep"]) for r in rows})


def med(arm, rep, k):
    return st.median(float(r[k]) for r in rows if r["arm"] == arm and int(r["rep"]) == rep and 11 <= int(r["call"]) <= 30)


def interval(d):
    n = len(d)
    w = sorted((d[i] + d[j]) / 2 for i in range(n) for j in range(i, n))
    k = max(int(n * (n + 1) / 4 - 1.6448536269514722 * (n * (n + 1) * (2 * n + 1) / 24) ** 0.5) - 1, 0)
    return f"{st.median(w):+.2f} [{w[k]:+.2f}, {w[len(w) - 1 - k]:+.2f}]"


out = [f"\n90% intervals, calls 11-30, {len(reps)} reps, ms (Hodges-Lehmann, signed-rank; method in ci90.py). The tables",
       "above give medians and quartiles instead.\n",
       "| arm - old | " + " | ".join(phases) + " |", "|---|" + "---:|" * len(phases)]
for arm in ("ctl", "new", "dexonly", "padded"):
    out.append(f"| {arm} | " + " | ".join(interval([med(arm, i, k) - med("old", i, k) for i in reps]) for k in phases) + " |")
# replaces the table of an earlier run, so that running it again changes nothing
with open(f"{here}/summary.txt") as f:
    kept = f.read().split("\n90% intervals, ")[0]
with open(f"{here}/summary.txt", "w") as f:
    f.write(kept + "\n".join(out) + "\n")
print("\n".join(out))
