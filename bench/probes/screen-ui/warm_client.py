#!/usr/bin/env python3
"""Host driver for the resident Adb2Ui helper (probe only).

Starts `adb shell -T 'CLASSPATH=... app_process / Adb2Ui serve'` once, then sends requests on its stdin
and times each round trip end to end on the host (request written -> last reply byte read).

usage: warm_client.py <adb> <serial> <outdir> <req> <n> [<req> <n> ...]
  req examples: "dump 0", "dump 100", "shot png", "shot jpeg80", "shot raw"
Writes <outdir>/warm-<req>.tsv (i, host_ms, device_ms, bytes) and the last reply body as
<outdir>/warm-<req>.bin. Uses ANDROID_ADB_SERVER_PORT from the environment (must be set).
"""
import os
import subprocess
import sys
import time

CMD = ("CLASSPATH=/data/local/tmp/adb2-ui.jar:/system/framework/uiautomator.jar "
       "exec app_process /system/bin Adb2Ui serve 2>/data/local/tmp/adb2-ui.err")


def read_exact(f, n):
    buf = bytearray()
    while len(buf) < n:
        chunk = f.read(n - len(buf))
        if not chunk:
            raise EOFError("helper closed stdout")
        buf += chunk
    return bytes(buf)


def read_line(f):
    buf = bytearray()
    while True:
        c = f.read(1)
        if not c:
            raise EOFError("helper closed stdout")
        if c == b"\n":
            return buf.decode()
        buf += c


def main():
    if not os.environ.get("ANDROID_ADB_SERVER_PORT"):
        sys.exit("set ANDROID_ADB_SERVER_PORT")
    adb, serial, outdir = sys.argv[1:4]
    pairs = sys.argv[4:]
    os.makedirs(outdir, exist_ok=True)
    t0 = time.perf_counter()
    p = subprocess.Popen([adb, "-s", serial, "shell", "-T", CMD], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0)
    # First request also pays connect; report it separately as "cold".
    first = True
    for i in range(0, len(pairs), 2):
        req, n = pairs[i], int(pairs[i + 1])
        tag = req.replace(" ", "-")
        rows = []
        body = b""
        for k in range(n):
            ts = time.perf_counter()
            p.stdin.write((req + "\n").encode())
            p.stdin.flush()
            hdr = read_line(p.stdout)
            ln, dev = hdr.split(" ", 1)
            if ln == "-1":
                sys.exit(f"helper error on {req!r}: {dev}")
            body = read_exact(p.stdout, int(ln))
            te = time.perf_counter()
            if first:
                print(f"cold_first_reply_ms\t{(te - t0) * 1e3:.1f}\t{req}", flush=True)
                first = False
            rows.append((k, (te - ts) * 1e3, float(dev), len(body)))
        with open(os.path.join(outdir, f"warm-{tag}.tsv"), "w") as f:
            f.write("i\thost_ms\tdevice_ms\tbytes\n")
            for r in rows:
                f.write(f"{r[0]}\t{r[1]:.2f}\t{r[2]:.2f}\t{r[3]}\n")
        with open(os.path.join(outdir, f"warm-{tag}.bin"), "wb") as f:
            f.write(body)
        hs = sorted(r[1] for r in rows[1:] or rows)
        ds = sorted(r[2] for r in rows[1:] or rows)
        print(f"{req}\tn={n}\thost_median_ms={hs[len(hs)//2]:.1f}\tdevice_median_ms={ds[len(ds)//2]:.1f}"
              f"\tmin={hs[0]:.1f}\tmax={hs[-1]:.1f}\tbytes={len(body)}", flush=True)
    p.stdin.write(b"quit\n")
    p.stdin.close()
    p.wait(timeout=10)


if __name__ == "__main__":
    main()
