#!/usr/bin/env python3
"""Trial-loop probe: a real consumer's stock trial recipe (shape of its benchmark script) vs one device-side call.

The "app" is a stand-in: a detached device process logs the marker D seconds after launch
(`log -t flutter BENCH {"phase":"done"}`), so both recipes wait for the same event.
Measures, per trial: adb processes spawned, wall time, and detection lag (wall from the moment the
marker was logged until the host knew). Interleaved A/B rounds.

usage: python3 -I trial_probe.py <adb> <serial> <rounds> <delay_s> <outdir>
"""
import json, subprocess, sys, time, os

adb, serial, rounds, delay, outdir = sys.argv[1], sys.argv[2], int(sys.argv[3]), float(sys.argv[4]), sys.argv[5]
PKG = "com.android.settings"
MARK = 'BENCH {"phase":"done"}'
DEV = "/data/local/tmp/adb2-beyond"
calls = 0

def run(*args, check=False):
    global calls
    calls += 1
    return subprocess.run([adb, "-s", serial, *args], capture_output=True, text=True, check=check)

def fake_app():
    # Not counted: it plays the app. Detached on the device; returns at once.
    # adbd keeps a shell open while a background child lives, so the stand-in runs in its own host
    # process (not waited for, not counted). Marker time = spawn + delay (+ ~one call of skew).
    t = time.monotonic()
    subprocess.Popen([adb, "-s", serial, "shell", f"sleep {delay}; log -t flutter '{MARK}'"],
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return t + delay

def stock_trial():
    global calls
    calls = 0
    t = time.monotonic()
    run("shell", "am", "force-stop", PKG)
    run("shell", f"echo '{{\"BENCH_MODEL\":\"m\"}}' > {DEV}/env.json; chmod a+r {DEV}/env.json")
    run("shell", "input", "keyevent", "KEYCODE_SLEEP")
    # cooling loop: one dumpsys battery per check (the emulator is always cool, so one check)
    run("shell", "dumpsys", "battery")
    run("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    run("shell", "dumpsys", "battery")
    run("logcat", "-c")
    run("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1")
    marker_at = fake_app()
    polls = 0
    for _ in range(600):
        time.sleep(1)
        polls += 1
        r = run("logcat", "-d", "-s", "flutter")
        if "BENCH" in r.stdout and '"phase":"done"' in r.stdout:
            break
    found_at = time.monotonic()
    run("shell", "dumpsys", "battery")
    r = run("logcat", "-d", "-s", "flutter")
    return {"recipe": "stock", "calls": calls, "polls": polls, "wall_ms": (time.monotonic() - t) * 1000,
            "detect_lag_ms": (found_at - marker_at) * 1000, "bytes_last_logcat": len(r.stdout)}

def one_call_trial():
    global calls
    calls = 0
    t = time.monotonic()
    # one adb process: the trial script runs on the device; the fake app is started from inside it
    # by the same detached-log trick, so the device-side script sees the same event.
    cmd = (f"(sleep {delay + 0.0}; log -t flutter '{MARK}') </dev/null >/dev/null 2>&1 & "
           f"sh {DEV}/trial_device.sh {PKG} 'phase\":\"done' 600 {DEV}/env.json")
    # NB: the fake app starts just before force-stop here; its delay is counted from that moment.
    start = time.monotonic()
    r = run("shell", cmd)
    end = time.monotonic()
    out = r.stdout.strip().splitlines()[-1] if r.stdout.strip() else "{}"
    return {"recipe": "one-call", "calls": calls, "polls": 0, "wall_ms": (end - t) * 1000,
            "detect_lag_ms": (end - (start + delay)) * 1000, "device_json": out}

def main():
    subprocess.run([adb, "-s", serial, "shell", f"mkdir -p {DEV}"], check=True)
    subprocess.run([adb, "-s", serial, "push", os.path.join(os.path.dirname(os.path.abspath(__file__)), "trial_device.sh"), f"{DEV}/"],
                   check=True, capture_output=True)
    res = []
    for i in range(rounds):
        for f in ((stock_trial, one_call_trial) if i % 2 == 0 else (one_call_trial, stock_trial)):
            r = f(); r["round"] = i; res.append(r)
            print(json.dumps(r), flush=True)
            time.sleep(1)
    with open(os.path.join(outdir, "trial.ndjson"), "w") as fh:
        for r in res:
            fh.write(json.dumps(r) + "\n")

main()
