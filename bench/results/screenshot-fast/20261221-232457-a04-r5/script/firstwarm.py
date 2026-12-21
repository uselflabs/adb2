#!/usr/bin/env python3
"""Time from a clean device (no agent) to the first warm (via native) adb2 screenshot.

usage: firstwarm.py <outdir> <shotdir> <scene> <sequences>
env as runner.py. Per sequence: untimed rm of adb2-agent-*, one stock shot (reference), then adb2
calls back to back (no sleep) until one is via native, at most 5. Rows: every call with ms, via,
agent_installed, fallback_reason; plus the sum of call times up to and including the first native call.
"""
import json, os, subprocess, sys, time
out, shots, scene, n = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
ADB, ADB2, S = os.environ["ADB"], os.environ["ADB2"], os.environ["SERIAL"]
MAX_LOAD = float(os.environ.get("MAX_LOAD", "8"))
tsv = open(os.path.join(out, f"{scene}-firstwarm.tsv"), "a")
if tsv.tell() == 0:
    tsv.write("seq\tcall\tname\tms\trc\tload1\tvia\tagent_pushed\tagent_installed\tnote\n")
for q in range(n):
    t0 = time.time()
    while os.getloadavg()[0] >= MAX_LOAD:
        if time.time() - t0 > 900:
            sys.exit("ABORT: load")
        time.sleep(5)
    pre = subprocess.run([ADB, "-s", S, "shell", "ls /data/local/tmp/ | grep '\\.part' ; rm -f /data/local/tmp/adb2-agent-*"], capture_output=True, text=True).stdout.split()
    tsv.write(f"{q}\tpre\tparts_before_rm\t\t\t\t\t\t\t{','.join(pre)}\n")
    with open(os.path.join(shots, f"{scene}-fw{q}-stock.png"), "wb") as fo:
        t = time.perf_counter(); r = subprocess.run([ADB, "-s", S, "exec-out", "screencap", "-p"], stdout=fo); ms = (time.perf_counter() - t) * 1e3
    tsv.write(f"{q}\t0\tstock\t{ms:.2f}\t{r.returncode}\t{os.getloadavg()[0]:.2f}\t\t\t\t\n")
    total = 0.0
    for c in range(1, 6):
        p = os.path.join(shots, f"{scene}-fw{q}-c{c}.png")
        t = time.perf_counter()
        r = subprocess.run([ADB2, "-s", S, "--json", "screenshot", "-o", p], capture_output=True)
        ms = (time.perf_counter() - t) * 1e3
        total += ms
        try:
            js = json.loads(r.stdout.decode().strip().splitlines()[-1])
        except Exception as e:
            js = {"fallback_reason": f"no json {e}"}
        via = js.get("via", "")
        tsv.write(f"{q}\t{c}\tadb2\t{ms:.2f}\t{r.returncode}\t{os.getloadavg()[0]:.2f}\t{via}\t{js.get('agent_pushed','')}\t{js.get('agent_installed','')}\t{(js.get('fallback_reason') or '').replace(chr(9),' ')}\n")
        tsv.flush()
        if via == "native":
            tsv.write(f"{q}\tsum\tto_first_native\t{total:.2f}\t\t\t\t\t\t{c} calls\n")
            break
    else:
        tsv.write(f"{q}\tsum\tno_native_in_5\t{total:.2f}\t\t\t\t\t\t\n")
    tsv.flush()
print("firstwarm done", scene)
