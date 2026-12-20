"""Alternating A/B of stock adb vs adb2 on stream-heavy exec-out commands (one invocation each, random order per pair),
so slow drift cannot favour one side. Output goes to /dev/null (bytes were cmp-checked by extra.sh).
Usage (repo root): ANDROID_ADB_SERVER_PORT=<port> python3 -I bench/probes/signoff/ab_stream.py SERIAL OUTDIR [PAIRS]"""
import json, os, random, statistics as st, subprocess, sys, time

serial, out, pairs = sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 40
assert os.environ.get("ANDROID_ADB_SERVER_PORT") not in (None, "", "5037")
os.makedirs(out, exist_ok=True)
cases = {"exec_out_16M": ["exec-out", "head -c 16777216 /dev/zero"], "screencap_png": ["exec-out", "screencap -p"],
         "exec_out_true": ["exec-out", "true"]}
bins = {"stock": "adb", "adb2": "target/release/adb2"}
res = {c: {b: [] for b in bins} for c in cases}
load = []
for c, args in cases.items():
    for b in bins:  # warm-up
        subprocess.run([bins[b], "-s", serial, *args], stdout=subprocess.DEVNULL, check=True)
    for i in range(pairs):
        order = list(bins); random.shuffle(order)
        for b in order:
            t = time.perf_counter()
            subprocess.run([bins[b], "-s", serial, *args], stdout=subprocess.DEVNULL, check=True)
            res[c][b].append((time.perf_counter() - t) * 1000)
        if i % 10 == 0:
            load.append((c, i, os.getloadavg()[0]))
json.dump({"pairs": pairs, "results_ms": res, "load1": load}, open(f"{out}/ab_stream.json", "w"), indent=1)
lines = ["| case | stock median ms | adb2 median ms | ratio stock/adb2 | adb2 faster in N of pairs | sd/mean stock, adb2 |",
         "|---|---:|---:|---:|---:|---|"]
for c in cases:
    s, a = res[c]["stock"], res[c]["adb2"]
    wins = sum(1 for x, y in zip(s, a) if y < x)
    lines.append(f"| {c} | {st.median(s):.1f} | {st.median(a):.1f} | {st.median(s)/st.median(a):.2f}x | {wins}/{len(s)} | "
                 f"{st.pstdev(s)/st.mean(s):.0%}, {st.pstdev(a)/st.mean(a):.0%} |")
lines.append(f"\nload1 samples: min {min(l[2] for l in load):.2f}, max {max(l[2] for l in load):.2f}")
open(f"{out}/SUMMARY.md", "w").write("\n".join(lines) + "\n"); print("\n".join(lines))
