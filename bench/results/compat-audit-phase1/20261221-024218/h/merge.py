#!/usr/bin/env python3 -I
"""merge.py RUNDIR: join control (stock vs stock), adb2 (adb2 vs stock) and tm60 (adb2 --timeout 600000 vs stock) results by case,
re-judge each non-SAME case after masking volatile tokens (log timestamps, pids, throughput), write results-merged.tsv and print totals."""
import os, re, sys, glob
D = sys.argv[1]
MASK = [(re.compile(rb"\d\d-\d\d \d\d:\d\d:\d\d\.\d+ +\d+ +\d+"), b"<TS>"), (re.compile(rb"\d{4}-\d\d-\d\d-\d\d-\d\d-\d\d"), b"<DATE>"), (re.compile(rb"pid:? \d+"), b"pid <N>"), (re.compile(rb"\(pid \d+\)"), b"(pid <N>)"),
        (re.compile(rb"[\d.]+ [KMG]?B/s"), b"<RATE>"), (re.compile(rb"in [\d.]+s"), b"in <T>s")]
def mask(b):
    for r, s in MASK: b = r.sub(s, b)
    return b
def load(label):
    res = {}
    for f in glob.glob(f"{D}/{label}/*/results.tsv"):
        for line in open(f).read().splitlines()[1:]:
            c = line.split("\t")
            res[c[1]] = (c, os.path.dirname(f))
    return res
ctl, a2, tm = load("control"), load("adb2"), load("tm60")
def masked_same(dirp, name):
    d = f"{dirp}/{name}"
    try:
        return all(mask(open(f"{d}/{x}.adb2","rb").read()) == mask(open(f"{d}/{x}.stock","rb").read()) for x in ("out","err"))
    except FileNotFoundError: return None
def classify(res, name):
    if name not in res: return "MISSING"
    c, dp = res[name]
    if c[0] == "SAME": return "SAME"
    ms = masked_same(dp, name)
    return "SAME-after-masking-volatile" if (ms and c[2] == c[3]) else "DIFF"
rows = []; tot = {}; tot_tm = {}; tot_ctl = {}
for name in a2:
    c, dp = a2[name]
    cls = classify(a2, name); tcls = classify(tm, name); ccls = ("SAME" if ctl[name][0][0] == "SAME" else "DIFF-stderr(volatile)") if name in ctl else "MISSING"
    via2 = c[5].strip(); viat = tm[name][0][5].strip() if name in tm else "-"
    rows.append((name, cls, c[0], ccls, tcls, via2, viat, c[2], c[3], c[6], c[7]))
    tot[cls] = tot.get(cls, 0) + 1; tot_tm[tcls] = tot_tm.get(tcls, 0) + 1
with open(f"{D}/results-merged.tsv", "w") as f:
    f.write("case\tclass\traw_adb2\tcontrol\ttm60_class\tvia_adb2\tvia_tm60\trc_adb2\trc_stock\tout_bytes\terr_bytes\n")
    for r in rows: f.write("\t".join(r) + "\n")
print("adb2", len(rows), tot); print("tm60", tot_tm)
print("not SAME (adb2):", [(r[0], r[1]) for r in rows if r[1] != "SAME"])
print("not SAME (tm60):", [(r[0], r[4]) for r in rows if r[4] != "SAME"])
print("via differs adb2 vs tm60:", [(r[0], r[5], r[6]) for r in rows if r[6] != "-" and r[5] != r[6]])
