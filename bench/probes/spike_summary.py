#!/usr/bin/env python3 -I
"""SUMMARY.md for one spike_m1m2.sh run directory: stock comparators with the drift gate, adb2
end-to-end numbers, and ratios against the fairest stock comparator. Everything printed is
computed from the raw files in the directory; usage: spike_summary.py <dir>"""
import glob
import os
import sys

d = sys.argv[1]
GATE = 15.0


def rd(path):
    return [float(x) for x in open(path).read().split()]


def med(v):
    """True median: the mean of the two middle samples when n is even."""
    s = sorted(v)
    return (s[(len(s) - 1) // 2] + s[len(s) // 2]) / 2


def pct(v, q):
    if q == 0.5:
        return med(v)
    s = sorted(v)
    return s[int((len(s) - 1) * q)]


print(f"# Summary of {os.path.basename(d.rstrip('/'))}\n")
print(open(f"{d}/env.txt").read().split("sha256")[0].strip().replace("\n", "  \n"))
print("\n## Stock adb, same session (median, ms)\n")
print("| comparator | before | after | drift % | gate (<= 15%) |")
print("|---|---:|---:|---:|---|")
valid = True
stock = {}
for k, label in [("A", "A: 50 sequential `adb shell getprop X`, per call"),
                 ("B", "B: one `adb shell` loop of 1000 getprop, per run"),
                 ("C", "C: one `adb shell getprop` (dump all), per run")]:
    b, a = med(rd(f"{d}/{k}_before.ms")), med(rd(f"{d}/{k}_after.ms"))
    drift = abs(a - b) / b * 100
    ok = drift <= GATE
    valid &= ok
    stock[k] = (b + a) / 2
    print(f"| {label} | {b:.2f} | {a:.2f} | {drift:.1f} | {'PASS' if ok else 'FAIL'} |")
print(f"\nRun validity (all drift gates): **{'VALID' if valid else 'INVALID: do not quote'}**")


def e2e(name):
    p = f"{d}/m/{name}.ns"
    return [x / 1e6 for x in rd(p)] if os.path.exists(p) else None


print("\n## adb2 end to end through `serve --stdio` (ms)\n")
print("| case | n | min | p50 | p90 | p99 | max |")
print("|---|---:|---:|---:|---:|---:|---:|")
rows = {}
for p in sorted(glob.glob(f"{d}/m/*.ns")):
    name = os.path.basename(p)[:-3]
    v = [x / 1e6 for x in rd(p)]
    rows[name] = v
    print(f"| {name} | {len(v)} | {min(v):.4f} | {pct(v, .5):.4f} | {pct(v, .9):.4f} | {pct(v, .99):.4f} | {max(v):.4f} |")

fair = min(stock["B"], stock["C"])
print(f"\nFairest stock comparator for reading 1000 properties: min(B, C) = {fair:.1f} ms "
      f"({'B' if stock['B'] <= stock['C'] else 'C'}).")
if "m1_getprop_1000_names_one_request" in rows:
    m1 = med(rows["m1_getprop_1000_names_one_request"])
    print(f"\n## Ratios (stock / adb2, medians)\n")
    print(f"- 1000 different props, one request: {m1:.2f} ms vs fairest stock {fair:.1f} ms = **{fair / m1:.0f}x**; "
          f"vs B {stock['B'] / m1:.0f}x; vs C {stock['C'] / m1:.0f}x; vs 1000 x A ({stock['A'] * 1000:.0f} ms) {stock['A'] * 1000 / m1:.0f}x")
if "m1_getprop_1000_separate_requests_total" in rows:
    t = med(rows["m1_getprop_1000_separate_requests_total"])
    print(f"- 1000 separate requests: {t:.0f} ms total vs 1000 x A = {stock['A'] * 1000:.0f} ms = {stock['A'] * 1000 / t:.1f}x; "
          f"vs fairest comparator {fair:.0f} ms = {fair / t:.2f}x")
if "m2_agent_exec_true" in rows and "m2_shell_true_shell_v2" in rows:
    print(f"- warm `true`: agent exec p50 {pct(rows['m2_agent_exec_true'], .5):.2f} ms, shell v2 p50 {pct(rows['m2_shell_true_shell_v2'], .5):.2f} ms")
if not valid:
    sys.exit(4)
