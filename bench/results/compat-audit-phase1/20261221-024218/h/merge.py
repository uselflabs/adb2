#!/usr/bin/env python3 -I
"""merge.py RUNDIR: join control (stock vs stock), adb2 (adb2 vs stock) and tm60 (adb2 --timeout 600000 vs stock) results by case,
re-judge each non-SAME case after masking volatile tokens (log timestamps, pids, throughput), write results-merged.tsv and print totals."""
import os, re, sys, glob
D = sys.argv[1]
MASK = [(re.compile(rb"\d\d-\d\d \d\d:\d\d:\d\d\.\d+ +\d+ +\d+"), b"<TS>"), (re.compile(rb"\d{4}-\d\d-\d\d-\d\d-\d\d-\d\d"), b"<DATE>"), (re.compile(rb"pid:? \d+"), b"pid <N>"), (re.compile(rb"\(pid \d+\)"), b"(pid <N>)"),
        (re.compile(rb"[\d.]+ [KMG]?B/s"), b"<RATE>"), (re.compile(rb"in [\d.]+s"), b"in <T>s"), (re.compile(rb"\b\d{4,6}\b"), b"<N>")]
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
rows = []; tot = {}
for name in a2:
    c, dp = a2[name]; v = c[0]
    cv = ctl.get(name, (["MISSING"],))[0][0]; tv = tm.get(name, (["MISSING"],))[0][0]
    via2 = c[5].strip()
    viat = tm[name][0][5].strip() if name in tm else "-"
    if v == "SAME": cls = "SAME"
    else:
        ms = masked_same(dp, name); rcsame = c[2] == c[3]
        cls = "SAME-after-masking-volatile" if (ms and rcsame) else "DIFF"
    rows.append((name, cls, v, cv, tv, via2, viat, c[2], c[3]))
    tot[cls] = tot.get(cls, 0) + 1
with open(f"{D}/results-merged.tsv", "w") as f:
    f.write("case\tclass\traw_adb2\tcontrol\ttm60\tvia_adb2\tvia_tm60\trc_adb2\trc_stock\n")
    for r in rows: f.write("\t".join(r) + "\n")
print(len(rows), tot)
print("tm60 non-SAME:", [(n, t) for n, _, _, _, t, *_ in rows if t not in ("SAME", "MISSING")][:40])
print("via differs adb2 vs tm60:", [(n, a, b) for n, _, _, _, _, a, b, *_ in rows if b not in ("-",) and a != b][:40])
