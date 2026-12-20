#!/usr/bin/env python3 -I
"""Stock-adb comparators for the M1/M2 spike, run in the same session as the adb2 numbers.

usage: spike_stock.py <names-file> <outdir> <tag>      (env: ANDROID_ADB_SERVER_PORT, ANDROID_SERIAL)
  A  50 sequential `adb shell getprop ro.product.model`          -> A_<tag>.ms   (ms per call)
  B  ONE `adb shell` running `for n in <1000 names>; do getprop $n; done`, 3 reps
                                                                 -> B_<tag>.ms (ms per rep), B_<tag>.out (stdout, first rep)
  C  ONE `adb shell getprop` (dump everything), 20 reps         -> C_<tag>.ms (ms per rep)
B and C are the fairest stock comparators for "read 1000 properties": one process start, no per-call
client overhead. A is what an agent loop does today.
"""
import subprocess
import os, sys
import time

names_file, out, tag = sys.argv[1:4]
# value files (property values) may go elsewhere than the result dir: see spike_m1m2.sh (privacy)
vals = os.environ.get("VALUES_DIR")
if not vals:
    sys.exit("refusing to run: VALUES_DIR is unset (property values must not default into the result dir)")
names = open(names_file).read().split()


def run(args):
    t = time.perf_counter()
    r = subprocess.run(["adb", "shell", *args], stdout=subprocess.PIPE, stdin=subprocess.DEVNULL, check=True)
    return (time.perf_counter() - t) * 1000, r.stdout


def save(name, ms):
    open(f"{out}/{name}_{tag}.ms", "w").write("".join(f"{x:.3f}\n" for x in ms))


if tag == "verify":  # one more stock loop, right after adb2's read, to tell volatile props from wrong ones
    open(f"{vals}/B_verify.out", "wb").write(run(["for n in " + " ".join(names[:1000]) + "; do getprop $n; done"])[1])
    sys.exit(0)

a = [run(["getprop", "ro.product.model"])[0] for _ in range(50)]
save("A", a)
loop = "for n in " + " ".join(names[:1000]) + "; do getprop $n; done"
b = []
for i in range(3):
    ms, o = run([loop])
    b.append(ms)
    if i == 0:
        open(f"{vals}/B_{tag}.out", "wb").write(o)
save("B", b)
c = [run(["getprop"])[0] for _ in range(20)]
save("C", c)
# true median (mean of the two middle samples when n is even), as spike_summary.py and spike_e2e
med = lambda v: (sorted(v)[(len(v) - 1) // 2] + sorted(v)[len(v) // 2]) / 2
print(f"stock[{tag}] A 50 sequential: total {sum(a):.0f} ms, median {med(a):.2f} ms/call | "
      f"B one shell loop of {len(names[:1000])} getprop: median {med(b):.0f} ms | C one `getprop` dump: median {med(c):.1f} ms")
