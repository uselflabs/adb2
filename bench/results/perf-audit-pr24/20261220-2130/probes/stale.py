#!/usr/bin/env python3 -I
"""devices staleness: poll serve `devices` and a stock track-devices reader while the emulator dies,
then kill the private server and check serve answers with an error, not a stale list.
usage: stale.py <adb2> <serial> <outfile> <emu-pid>   env ANDROID_ADB_SERVER_PORT"""
import json, os, subprocess, sys, threading, time
adb2, serial, outf, emupid = sys.argv[1:5]
port = os.environ["ANDROID_ADB_SERVER_PORT"]
log = []; T0 = time.perf_counter(); now = lambda: (time.perf_counter() - T0) * 1000
env = {k: v for k, v in os.environ.items() if k != "ANDROID_SERIAL"}
p = subprocess.Popen([adb2, "serve", "--stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
i = 0
def call(m):
    global i; i += 1
    p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": i, "method": m, "params": {}}) + "\n").encode()); p.stdin.flush()
    return p.stdout.readline().decode().strip()
tr = subprocess.Popen(["adb", "track-devices"], stdout=subprocess.PIPE, env=env)
def reader():
    while True:
        h = tr.stdout.read(4)
        if not h: return
        body = tr.stdout.read(int(h, 16)).decode()
        log.append((now(), "stock-track", body.replace("\n", "|")))
threading.Thread(target=reader, daemon=True).start()
time.sleep(0.5)
last = None
def poll(until_ms):
    global last
    while now() < until_ms:
        r = call("devices")
        if r != last:
            log.append((now(), "serve-devices", r)); last = r
        time.sleep(0.001)
poll(now() + 500)
log.append((now(), "action", f"adb -s {serial} emu kill"))
subprocess.run(["adb", "-s", serial, "emu", "kill"], env=env)
log.append((now(), "action", "emu kill returned"))
poll(now() + 15000)
alive = subprocess.run(["kill", "-0", emupid]).returncode == 0
log.append((now(), "info", f"emulator pid {emupid} alive={alive}"))
log.append((now(), "action", f"adb -P {port} kill-server"))
subprocess.run(["adb", "-P", port, "kill-server"], env=env)
poll(now() + 5000)
p.stdin.close(); p.wait()
open(outf, "w").write("".join(f"{t:10.1f} ms  {k:14s} {v}\n" for t, k, v in sorted(log)))
print(open(outf).read())
