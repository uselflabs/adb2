#!/usr/bin/env python3 -I
"""run.sh's load/build gate (#186). Usage: gate.py MARKS SAMPLES SAMPLER_ALIVE(0|1)

Prints one line per reason the run is INVALID; no output means it passes. No evidence of a quiet
host is not a quiet host: a sampler that died, wrote nothing, or has no sample for an arm fails.
"""
import sys

marks = [l.split() for l in open(sys.argv[1])]
samples = [x for x in (l.split() for l in open(sys.argv[2])) if len(x) == 3]
if sys.argv[3] != "1":
    print("the load sampler had died before the last arm ended")
if not samples:
    print("no load samples")
spans = {}
for t, d, c, edge in marks:
    spans.setdefault((d, c), {})[edge] = int(t)
if not spans:
    print("no timed arm was marked")
for (d, c), s in spans.items():
    during = [x for x in samples if s["start"] <= int(x[0]) <= s["end"]]
    # the neighbours too: a build or a load spike just outside the second it fell in still counts
    near = [x for x in samples if s["start"] - 2 <= int(x[0]) <= s["end"] + 2]
    # one sample a second, so at least half of those the arm's length calls for; an arm under two
    # seconds may fall between two, and then a neighbour stands for it
    length = s["end"] - s["start"]
    have, need = (len(during), length // 2) if length >= 2 else (len(near), 1)
    if have < need:
        print(f"{d}/{c}: {have} load samples for a {length} s arm, need {need}")
    hit = [x for x in near if float(x[1]) >= 8 or int(x[2]) > 0]
    if hit:
        print(f"{d}/{c}: {len(hit)} samples with load1 >= 8 or a build (max load1 {max(float(x[1]) for x in hit)})")
