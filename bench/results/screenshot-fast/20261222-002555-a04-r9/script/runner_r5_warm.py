#!/usr/bin/env python3
"""perf-auditor runner for PR #171 round-5 re-audit on the USB A04 (interleaved, per-row load1).

usage: runner.py <outdir> <shotdir> <scene> <mode warm|cold> <rounds> <warmup>
env: ADB, ADB2, SERIAL, ANDROID_ADB_SERVER_PORT, ADB2_AGENT_DIR, AGENT_PATH (device path of the agent)
Every candidate writes its PNG to a host file (both sides pay the host write). Rows are appended as
they are taken. A round starts only when load1 < MAX_LOAD (8); after 15 min of waiting it aborts
instead of timing. adb2 runs use --json; a run whose JSON is not via=native with the expected
agent_pushed is recorded and makes the session INVALID (exit 4).
Round 5: a cold call is expected to be served by stock (via != native, fallback_reason
"agent-installing...") while the agent installs; its via/fallback_reason/agent_installed are recorded,
and after it (untimed) the device is listed for the agent file and any .part leftovers.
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
    """Gate before every timed command; returns True when it had to wait."""
    t0 = time.time(); waited = False
    while load1() >= MAX_LOAD:
        waited = True
        if time.time() - t0 > 900:
            sys.exit(f"ABORT: load1 {load1():.2f} >= {MAX_LOAD} for 15 min, the rest not timed")
        time.sleep(5)
    return waited

def untimed_rm():
    # list first: the rm glob also removes .part leftovers, which are what we look for
    r = subprocess.run([ADB, "-s", S, "shell", "ls /data/local/tmp/ | grep '\\.part' ; rm -f /data/local/tmp/adb2-agent-*"],
                       capture_output=True, text=True)
    return ",".join(r.stdout.split())

FOCUS = {"home": "com.sec.android.app.launcher", "settings": "com.android.settings"}[scene]

def ensure_awake():
    """Untimed: the phone dozes during load waits. Re-wake and re-enter the scene when it did."""
    st = subprocess.run([ADB, "-s", S, "shell", 'dumpsys power | grep mWakefulness=; dumpsys window | grep -E "isKeyguardShowing=|mCurrentFocus="'],
                        capture_output=True, text=True).stdout
    if "mWakefulness=Awake" in st and "isKeyguardShowing=false" in st and FOCUS in st:
        return ""
    go = "input keyevent KEYCODE_HOME" if scene == "home" else "am start -W -a android.settings.SETTINGS >/dev/null 2>&1"
    subprocess.run([ADB, "-s", S, "shell", f"input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; sleep 1; {go}; sleep 3"],
                   stdout=subprocess.DEVNULL)
    return "rewoken"

def untimed_ls():
    r = subprocess.run([ADB, "-s", S, "shell", "ls /data/local/tmp/ | grep adb2 || true"],
                       capture_output=True, text=True)
    names = r.stdout.split()
    return (str(any(n == os.path.basename(AP) for n in names)),
            str(sum(".part" in n for n in names)), ",".join(names))

def run(name, argv, stdout_path):
    with open(stdout_path, "wb") as fo:
        t = time.perf_counter()
        r = subprocess.run(argv, stdout=fo, stderr=subprocess.PIPE)
        ms = (time.perf_counter() - t) * 1e3
    return ms, r.returncode, r.stderr.decode(errors="replace").strip()[:300]

tsv = open(os.path.join(out, f"{tag}.tsv"), "a")
if tsv.tell() == 0:
    tsv.write("round\torder\tname\tms\trc\tload1_before\tload1_after\twake\tparts_before_rm\tvia\tagent_pushed\tagent_installed\tagent_on_device_after\tparts_after\tdevice_adb2_files\tjson_duration_ms\tnote\n")
bad = 0
for r in range(-warm, rounds):
    wait_load()
    wake = ensure_awake()
    c = cands(r)
    k = r % len(c)
    order = c[k:] + c[:k]
    for i, (name, argv, so, png) in enumerate(order):
        if wait_load():
            wake = (wake + " " + ensure_awake()).strip()
        pre = ""
        if name == "adb2" and mode == "cold":
            pre = untimed_rm()
        lb = load1()
        ms, rc, err = run(name, argv, so)
        la = load1()
        via, pushed, inst, note, dur = "", "", "", err, ""
        on_dev, parts, files = "", "", ""
        if name == "adb2":
            try:
                js = json.loads(open(so).read().strip().splitlines()[-1])
                via, pushed = js.get("via", ""), str(js.get("agent_pushed", ""))
                inst, dur = str(js.get("agent_installed", "")), str(js.get("duration_ms", ""))
                note = js.get("fallback_reason", "") or ""
                if mode == "warm":
                    ok = via == "native" and pushed == "False"
                else:
                    ok = js.get("ok") is True and via != "native" and note.startswith("agent-installing")
                if not ok:
                    note = f"UNEXPECTED via={via} pushed={pushed} installed={inst} {note}"
                    bad += r >= 0
            except Exception as e:
                note = f"no json: {e}"; bad += r >= 0
            if mode == "cold":
                on_dev, parts, files = untimed_ls()
        elif rc != 0:
            bad += r >= 0
        if r >= 0:
            note = note.replace("\t", " ").replace("\n", " ")
            tsv.write(f"{r}\t{i}\t{name}\t{ms:.2f}\t{rc}\t{lb:.2f}\t{la:.2f}\t{wake}\t{pre}\t{via}\t{pushed}\t{inst}\t{on_dev}\t{parts}\t{files}\t{dur}\t{note}\n")
            tsv.flush()
print(f"{tag}: done, invalid rows={bad}")
sys.exit(4 if bad else 0)
