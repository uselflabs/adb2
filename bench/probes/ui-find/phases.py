#!/usr/bin/env python3 -I
"""Where the time of a fresh-process warm `adb2 ui dump` goes (#73 slice 3).

  PORT=51xx SERIAL=<serial> [ADB2=target/release/adb2] [ADB=adb] [N=40] [OUT=dir] \
    python3 -I bench/probes/ui-find/phases.py

Needs a RELEASE adb2 (the marks of `adb2_core::phase` are in the binary, off unless
ADB2_PHASE_LOG is set). Starts a helper, then runs N fresh `ui dump --via agent` processes, each
with its own mark file, and reports the median of every phase from the spawn to the exit, plus two
floors measured the same way: `adb2 --adb2-version` (process start and exit) and stock
`adb shell true` (one adb server round trip and a shell). Marks: main, secret_loaded, tcp_start,
tcp_connected, tport_okay (host:tport answered by the server), service_okay (adbd opened the
localabstract socket), hs_read x2 (the helper's greeting, then its handshake reply), req_sent,
reply (the dump came back), output_done. Never port 5037.
"""
import os, statistics, subprocess, sys, tempfile, time

PORT, SERIAL = os.environ["PORT"], os.environ["SERIAL"]
try:
    _port = int(PORT)  # as stock reads it (ParseInt): 05037 is 5037
except ValueError:
    sys.exit("PORT must be a number")
assert 1 <= _port <= 65535 and _port != 5037, "refusing port 5037"
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
ADB2 = os.environ.get("ADB2", os.path.join(ROOT, "target/release/adb2"))
ADB = os.environ.get("ADB", "adb")
N = int(os.environ.get("N", "40"))
OUT = os.environ.get("OUT") or os.path.join(ROOT, "bench/results/ui-find", time.strftime("%Y%m%d-%H%M%S") + "-phases")
os.makedirs(OUT, exist_ok=True)
state = tempfile.mkdtemp(prefix="adb2-phases-")
env = dict(os.environ, ANDROID_ADB_SERVER_PORT=PORT, ADB_USB=os.environ.get("ADB_USB", "0"), ADB2_STATE_DIR=state)
for k in ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS", "ANDROID_SERIAL", "ADB2_PHASE_LOG"):
    env.pop(k, None)
log = open(os.path.join(OUT, "phases.txt"), "w")


def say(s=""):
    print(s)
    log.write(s + "\n")
    log.flush()


def own_dir():
    # `ui_helper::device_dir`: adb2-ui-<first 8 hex digits of sha256(secret)>; only this run's secret, never a neighbour's
    import hashlib
    try:
        return "/data/local/tmp/adb2-ui-" + hashlib.sha256(open(os.path.join(state, "secret"), "rb").read()).hexdigest()[:8]
    except OSError:
        return None


sh = lambda *a, **k: subprocess.run(list(a), env=dict(env, **k.get("env", {})), capture_output=True, stdin=subprocess.DEVNULL)
try:
    r = sh(ADB2, "-s", SERIAL, "ui", "dump", "--via", "agent")
    assert r.stdout.startswith(b"<?xml"), r.stderr
    say(f"device <serial>, port {PORT}, N={N}, binary {ADB2}, load {os.getloadavg()[0]:.2f}")
    rows, totals = [], []
    order = ["spawn", "main", "secret_loaded", "tcp_start", "tcp_connected", "tport_okay", "service_okay", "hs_read1", "hs_read2", "req_sent", "reply", "output_done", "exit"]
    for i in range(N + 3):
        mf = os.path.join(state, f"marks{i}")
        t0 = time.time_ns()
        p = subprocess.run([ADB2, "-s", SERIAL, "ui", "dump", "--via", "agent"], env=dict(env, ADB2_PHASE_LOG=mf), capture_output=True, stdin=subprocess.DEVNULL)
        t1 = time.time_ns()
        assert p.stdout.startswith(b"<?xml")
        marks, seen = {"spawn": t0, "exit": t1}, 0
        for line in open(mf):
            n, ns = line.split()
            if n == "hs_read":
                seen += 1
                n = f"hs_read{seen}"
            marks.setdefault(n, int(ns))
        if i >= 3:  # three warm-ups
            rows.append(marks)
    say("\nphase                              median ms   min   max   (from the previous mark)")
    prev = "spawn"
    for k in order[1:]:
        d = [(r[k] - r[prev]) / 1e6 for r in rows if k in r and prev in r]
        say(f"{prev:>14} -> {k:<14} {statistics.median(d):9.2f} {min(d):6.2f} {max(d):6.2f}")
        prev = k
    tot = [(r["exit"] - r["spawn"]) / 1e6 for r in rows]
    say(f"{'total spawn -> exit':<32} {statistics.median(tot):9.2f} {min(tot):6.2f} {max(tot):6.2f}")
    say("\nfloors, same method (spawn -> exit):")
    for name, cmd in (("adb2 --adb2-version (process start + exit)", [ADB2, "--adb2-version"]), ("stock adb shell true (server + device round trip)", [ADB, "-s", SERIAL, "shell", "true"]), ("stock adb get-state (server + transport, no shell)", [ADB, "-s", SERIAL, "get-state"])):
        ts = []
        for _ in range(N + 3):
            a = time.time_ns()
            subprocess.run(cmd, env=env, capture_output=True, stdin=subprocess.DEVNULL)
            ts.append((time.time_ns() - a) / 1e6)
        ts = ts[3:]
        say(f"  {name:<52} median {statistics.median(ts):7.2f} ms  min {min(ts):.2f}")
finally:
    sh(ADB2, "-s", SERIAL, "ui", "release")
    d = own_dir()
    if d:
        sh(ADB, "-s", SERIAL, "shell", f"rm -rf {d}")
        say(f"removed device dir {d}")
    import shutil
    shutil.rmtree(state, ignore_errors=True)
