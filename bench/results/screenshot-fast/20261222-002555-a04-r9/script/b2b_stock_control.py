#!/usr/bin/env python3
"""Control for the b2b cell: does a stock `exec-out screencap -p` issued the moment another one returns cost more by
itself (no helper, no adb2)? usage: b2b_stock_control.py <out.tsv> <shotdir> <scene> <pairs>; env ADB, SERIAL. Gated load1 < 8
before each pair; 2 s idle between pairs (block A's coldA is preceded by untimed device commands, not idle)."""
import os, subprocess, sys, time
out, shots, scene, n = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
ADB, S = os.environ["ADB"], os.environ["SERIAL"]
t = open(out, "a")
if t.tell() == 0: t.write("scene\tpair\tfirst_ms\tsecond_ms\tsecond_minus_first\tload1\n")
def shot(p):
    with open(p, "wb") as fo:
        a = time.perf_counter(); subprocess.run([ADB, "-s", S, "exec-out", "screencap", "-p"], stdout=fo); return (time.perf_counter() - a) * 1e3
for i in range(-1, n):
    while os.getloadavg()[0] >= 8: time.sleep(5)
    subprocess.run([ADB, "-s", S, "shell", "true"])
    a = shot(f"{shots}/{scene}-ctl{i}-1.png"); b = shot(f"{shots}/{scene}-ctl{i}-2.png")
    if i >= 0: t.write(f"{scene}\t{i}\t{a:.2f}\t{b:.2f}\t{b-a:.2f}\t{os.getloadavg()[0]:.2f}\n"); t.flush()
    time.sleep(2)
