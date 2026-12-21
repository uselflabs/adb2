#!/usr/bin/env python3
"""perf-auditor runner for PR #171 on the USB A04 (interleaved, per-row load1, no silent fallback).

usage: runner.py <outdir> <shotdir> <scene> <mode warm|cold> <rounds> <warmup>
env: ADB, ADB2, SERIAL, ANDROID_ADB_SERVER_PORT, ADB2_AGENT_DIR, AGENT_PATH (device path of the agent)
Every candidate writes its PNG to a host file (both sides pay the host write). Rows are appended as
they are taken. A round starts only when load1 < MAX_LOAD (8); after 15 min of waiting it aborts
instead of timing. adb2 runs use --json; a run whose JSON is not via=native with the expected
agent_pushed is recorded and makes the session INVALID (exit 4).
"""
import json, os, subprocess, sys, time

out, shots, scene, mode, rounds, warm = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]), int(sys.argv[6])
ADB, ADB2, S = os.environ["ADB"], os.environ["ADB2"], os.environ["SERIAL"]
AP = os.environ["AGENT_PATH"]
MAX_LOAD = float(os.environ.get("MAX_LOAD", "8"))
os.makedirs(out, exist_ok=True); os.makedirs(shots, exist_ok=True)
tag = f"{scene}-{mode}"

def cands(r):
    f = lambda n: os.path.join(shots, f"{tag}-r{r:02d}-{n}.png")
    j = os.path.join(shots, f"{tag}-r{r:02d}-adb2.json")
    c = [("stock", [ADB, "-s", S, "exec-out", "screencap", "-p"], f("stock"), None),
         ("adb2", [ADB2, "-s", S, "--json", "screenshot", "-o", f("adb2")], j, f("adb2"))]
    if mode == "warm":
        c.append(("pipe", [ADB, "-s", S, "shell", "-T", f"screencap | {AP} encode png-fast"], f("pipe"), None))
    c.append(("stock_again", [ADB, "-s", S, "exec-out", "screencap", "-p"], f("stock_again"), None))
    return c

def load1():
    return os.getloadavg()[0]

def wait_load():
    t0 = time.time()
    while load1() >= MAX_LOAD:
        if time.time() - t0 > 900:
            sys.exit(f"ABORT: load1 {load1():.2f} >= {MAX_LOAD} for 15 min, nothing timed")
        time.sleep(5)

def untimed_rm():
    subprocess.run([ADB, "-s", S, "shell", "rm -f /data/local/tmp/adb2-agent-*"], check=True,
                   stdout=subprocess.DEVNULL)

def run(name, argv, stdout_path):
    with open(stdout_path, "wb") as fo:
        t = time.perf_counter()
        r = subprocess.run(argv, stdout=fo, stderr=subprocess.PIPE)
        ms = (time.perf_counter() - t) * 1e3
    return ms, r.returncode, r.stderr.decode(errors="replace").strip()[:300]

tsv = open(os.path.join(out, f"{tag}.tsv"), "a")
if tsv.tell() == 0:
    tsv.write("round\torder\tname\tms\trc\tload1_before\tload1_after\tvia\tagent_pushed\tnote\n")
bad = 0
for r in range(-warm, rounds):
    wait_load()
    c = cands(r)
    k = r % len(c)
    order = c[k:] + c[:k]
    for i, (name, argv, so, png) in enumerate(order):
        if name == "adb2" and mode == "cold":
            untimed_rm()
        lb = load1()
        ms, rc, err = run(name, argv, so)
        la = load1()
        via, pushed, note = "", "", err
        if name == "adb2":
            try:
                js = json.loads(open(so).read().strip().splitlines()[-1])
                via, pushed = js.get("via", ""), str(js.get("agent_pushed", ""))
                want = "True" if mode == "cold" else "False"
                if via != "native" or pushed != want:
                    note = f"FALLBACK/UNEXPECTED via={via} pushed={pushed} {js.get('fallback_reason','')}"
                    bad += r >= 0
            except Exception as e:
                note = f"no json: {e}"; bad += r >= 0
        elif rc != 0:
            bad += r >= 0
        if r >= 0:
            tsv.write(f"{r}\t{i}\t{name}\t{ms:.2f}\t{rc}\t{lb:.2f}\t{la:.2f}\t{via}\t{pushed}\t{note}\n")
            tsv.flush()
print(f"{tag}: done, invalid rows={bad}")
sys.exit(4 if bad else 0)
