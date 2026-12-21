#!/usr/bin/env python3
"""#74 interleaved A/B: one-shot commands against a resident capture session (probe only).

The resident candidate is one long-lived `adb shell -T` running
`ShotSrv serve sf cpu | rawenc --loop` on the device; a shot is one stdin line, and the reply is a
u32le length plus a PNG. Its time is host wall from the request write to the last reply byte, so it
includes the adb channel round trip but not the one-time session start (reported separately).

Rounds are rotated; each waits (bounded 10 min) until load1 < AB_MAX_LOAD (default 8, the team rule),
and load1 is recorded per round. Candidate 0 is the baseline; a second copy of it at the end of the
list is the same-session drift check. Each round also pixcmp's the resident PNG and the one-shot
PNGs against that round's stock PNG.

usage: ab_resident.py <serial> <outdir> <rounds> <warmup>
needs ANDROID_ADB_SERVER_PORT set, probes pushed to /data/local/tmp (shotsrv.jar, libshotjni.so, rawenc).
"""
import json
import os
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
PIXCMP = os.path.join(HERE, "..", "rawenc", "target", "release", "pixcmp")
SERVE = ("CLASSPATH=/data/local/tmp/shotsrv.jar app_process /system/bin ShotSrv serve sf cpu "
         "2>/data/local/tmp/shotsrv.err | /data/local/tmp/rawenc png-fast --loop 2>/data/local/tmp/rawenc-loop.err")


def main():
    ser, outdir, rounds, warmup = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
    os.makedirs(outdir, exist_ok=True)
    adb = ["adb", "-s", ser]
    cmds = {
        "stock_png": "exec-out screencap -p",
        "shellT_pngfast": "shell -T 'screencap | /data/local/tmp/rawenc png-fast 2>/dev/null'",
        "java_oneshot_pngfast": ("shell -T 'CLASSPATH=/data/local/tmp/shotsrv.jar app_process /system/bin "
                                 "ShotSrv once sf cpu 2>/dev/null | /data/local/tmp/rawenc png-fast 2>/dev/null'"),
    }
    names = ["stock_png", "shellT_pngfast", "java_oneshot_pngfast", "resident_sf_cpu_pngfast", "stock_png_again"]

    t = time.perf_counter()
    srv = subprocess.Popen(adb + ["shell", "-T", SERVE], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def resident(path):
        t0 = time.perf_counter()
        srv.stdin.write(b"s\n")
        srv.stdin.flush()
        n = int.from_bytes(read_exact(srv.stdout, 4), "little")
        body = read_exact(srv.stdout, n)
        ms = (time.perf_counter() - t0) * 1e3
        with open(path, "wb") as f:
            f.write(body)
        return ms

    first_ms = resident(os.path.join(outdir, "resident-first.png"))
    start_ms = (time.perf_counter() - t) * 1e3

    def run(name, path):
        if name.startswith("resident"):
            return resident(path)
        c = cmds[name.replace("_again", "")]
        t0 = time.perf_counter()
        with open(path, "wb") as f:
            r = subprocess.run(" ".join(adb) + " " + c, shell=True, stdout=f, stderr=subprocess.DEVNULL)
        ms = (time.perf_counter() - t0) * 1e3
        if r.returncode != 0:
            raise SystemExit(f"{name} rc={r.returncode}")
        return ms

    for _ in range(warmup):
        for n in names:
            run(n, os.path.join(outdir, f"warm-{n}.png"))
    rows, eq = [], []
    max_load = float(os.environ.get("AB_MAX_LOAD", "8"))
    for r in range(rounds):
        deadline = time.time() + 600
        while os.getloadavg()[0] >= max_load and time.time() < deadline:
            time.sleep(5)
        order = names[r % len(names):] + names[:r % len(names)]
        for n in order:
            ms = run(n, os.path.join(outdir, f"r-{n}.png"))
            rows.append((r, n, ms, os.getloadavg()[0]))
        for n in names[1:]:
            out = subprocess.run([PIXCMP, os.path.join(outdir, "r-stock_png.png"), os.path.join(outdir, f"r-{n}.png")],
                                 capture_output=True, text=True).stdout.strip()
            eq.append((r, n, out))
    srv.stdin.close()
    srv.wait(timeout=30)

    with open(os.path.join(outdir, "ab.tsv"), "w") as f:
        f.write("round\tname\tms\tload1\n")
        for row in rows:
            f.write(f"{row[0]}\t{row[1]}\t{row[2]:.2f}\t{row[3]:.2f}\n")
    with open(os.path.join(outdir, "pixcmp.tsv"), "w") as f:
        f.write("round\tcandidate_vs_same_round_stock_png\tpixcmp\n")
        for e in eq:
            f.write(f"{e[0]}\t{e[1]}\t{e[2]}\n")
    by = {n: [x[2] for x in rows if x[1] == n] for n in names}
    summary = {"resident_session_start_ms_incl_first_shot": start_ms, "resident_first_shot_ms": first_ms,
               "load1": [x[3] for x in rows]}
    lines = [f"{'candidate':28} {'median_ms':>10} {'min':>8} {'max':>8} {'x_vs_stock':>11}"]
    for n in names:
        ratios = [by["stock_png"][i] / by[n][i] for i in range(rounds)]
        s = {"median_ms": statistics.median(by[n]), "min_ms": min(by[n]), "max_ms": max(by[n]), "n": rounds,
             "speedup_median_of_round_ratios": statistics.median(ratios)}
        summary[n] = s
        lines.append(f"{n:28} {s['median_ms']:10.1f} {s['min_ms']:8.1f} {s['max_ms']:8.1f} "
                     f"{s['speedup_median_of_round_ratios']:10.2f}x")
    ld = [x[3] for x in rows]
    lines.append(f"load1 min/median/max: {min(ld):.1f}/{statistics.median(ld):.1f}/{max(ld):.1f}")
    lines.append(f"resident session start incl. first shot: {start_ms:.0f} ms (first shot {first_ms:.0f} ms)")
    with open(os.path.join(outdir, "ab-summary.json"), "w") as f:
        json.dump(summary, f, indent=1)
    with open(os.path.join(outdir, "ab.txt"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print("\n".join(lines))
    for name in os.listdir(outdir):
        if name.endswith(".png"):
            os.remove(os.path.join(outdir, name))


def read_exact(f, n):
    buf = bytearray()
    while len(buf) < n:
        chunk = f.read(n - len(buf))
        if not chunk:
            raise EOFError("resident session closed")
        buf += chunk
    return bytes(buf)


if __name__ == "__main__":
    main()
