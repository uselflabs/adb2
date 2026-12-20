#!/usr/bin/env python3
"""Compact logcat view for agents: counts per level, top tags, and E/F lines deduplicated with counts.

usage: python3 -I log_summary.py <logcat -d output (threadtime)> [max_error_lines]
"""
import collections, re, sys

LINE = re.compile(r"^\S+ \S+\s+\d+\s+\d+ ([VDIWEF]) (.+?)\s*: (.*)$")
lvl, tags, errs = collections.Counter(), collections.Counter(), collections.Counter()
for raw in open(sys.argv[1], errors="replace"):
    m = LINE.match(raw.rstrip("\n"))
    if not m:
        continue
    l, t, msg = m.groups()
    lvl[l] += 1
    tags[t] += 1
    if l in "EF":
        errs[f"{l} {t}: {re.sub(r'[0-9a-f]{6,}|\\d+', '#', msg)[:120]}"] += 1
cap = int(sys.argv[2]) if len(sys.argv) > 2 else 15
print("levels " + " ".join(f"{k}={lvl[k]}" for k in "VDIWEF" if lvl[k]))
print("top_tags " + " ".join(f"{t}={n}" for t, n in tags.most_common(8)))
for e, n in errs.most_common(cap):
    print(f"{n}x {e}")
