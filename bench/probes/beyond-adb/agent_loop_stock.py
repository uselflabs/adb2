#!/usr/bin/env python3
"""A typical agent task done the stock way, as a real consumer's QA script does it:
open Settings, go to "Network & internet", verify "Airplane mode" is shown and off, report crashes.
Counts adb processes, wall time, and bytes the agent has to read (tokens ~ bytes/4).

usage: python3 -I agent_loop_stock.py <adb> <serial> <rounds> <outdir>
"""
import json, os, re, subprocess, sys, time

adb, serial, rounds, outdir = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]

def once():
    calls, nbytes = 0, 0
    def run(*a):
        nonlocal calls, nbytes
        calls += 1
        r = subprocess.run([adb, "-s", serial, *a], capture_output=True, text=True)
        nbytes += len(r.stdout) + len(r.stderr)
        return r.stdout
    def tree():
        run("shell", "uiautomator", "dump", "/sdcard/al.xml")
        return run("shell", "cat", "/sdcard/al.xml")
    t = time.monotonic()
    run("shell", "am", "force-stop", "com.android.settings")
    run("shell", "am", "start", "-W", "-n", "com.android.settings/.Settings")
    xml = ""
    for _ in range(10):  # wait until the row is on screen (poll the tree, as that QA script does)
        xml = tree()
        if 'text="Network &amp; internet"' in xml:
            break
        time.sleep(0.5)
    m = re.search(r'text="Network &amp; internet"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', xml)
    x, y = (int(m[1]) + int(m[3])) // 2, (int(m[2]) + int(m[4])) // 2
    run("shell", "input", "tap", str(x), str(y))
    ok = False
    for _ in range(10):
        time.sleep(0.5)
        xml = tree()
        if 'text="Airplane mode"' in xml:
            ok = 'checked="false"' in xml.split('text="Airplane mode"', 1)[1][:3000]
            break
    focus = run("shell", "dumpsys", "window")  # which activity is in front (agents read all of it)
    crash = run("logcat", "-d", "-b", "crash")
    return {"calls": calls, "wall_ms": (time.monotonic() - t) * 1000, "bytes_read": nbytes,
            "tokens_est": nbytes // 4, "verified": ok, "crash_bytes": len(crash),
            "focus_ok": "Settings" in focus}

res = []
for i in range(rounds):
    r = once(); r["round"] = i; res.append(r); print(json.dumps(r), flush=True)
subprocess.run([adb, "-s", serial, "shell", "rm", "-f", "/sdcard/al.xml"])
with open(os.path.join(outdir, "agent_loop_stock.ndjson"), "w") as f:
    f.writelines(json.dumps(r) + "\n" for r in res)
