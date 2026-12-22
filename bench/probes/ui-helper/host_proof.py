#!/usr/bin/env python3
"""Emulator proof of `adb2 screenshot` through the capture helper (#169), with the real binary.
Notes, not a benchmark claim.

  export ANDROID_ADB_SERVER_PORT=51xx ADB_USB=0
  python3 -I bench/probes/ui-helper/host_proof.py SERIAL ADB2 OUTDIR [REPS]

Uses a fresh ADB2_STATE_DIR (so a fresh secret and device directory), stock adb from PATH, and
exact.sh for the pixels (cargo build --release in bench/probes/screen-ui/rawenc first). It waits
over five minutes once, for the helper to idle out. No frame is saved.
"""
import atexit, hashlib, json, os, shutil, signal, subprocess, sys, tempfile, time

# an interrupted run still restores and removes what it changed (atexit)
STOP = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


def stopped(n, _):
    for s in STOP:
        signal.signal(s, signal.SIG_IGN)  # a second one must not cut the restore short
    sys.exit(128 + n)


for s in STOP:
    signal.signal(s, stopped)

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
port = os.environ.get("ANDROID_ADB_SERVER_PORT", "")
if not (port.isdigit() and 5130 <= int(port) <= 5199 and port != "5146" and os.environ.get("ADB_USB") == "0"):
    sys.exit("set ANDROID_ADB_SERVER_PORT to your private port in 5130-5199, and ADB_USB=0")
serial, adb2, outdir = sys.argv[1], os.path.abspath(sys.argv[2]), sys.argv[3]
reps = int(sys.argv[4]) if len(sys.argv) > 4 else 6
if not serial.startswith("emulator-"):
    sys.exit("emulator only")
os.makedirs(outdir, exist_ok=True)
log = open(os.path.join(outdir, "host.log"), "w")
tmp = tempfile.mkdtemp(prefix="adb2-host-proof-")
atexit.register(shutil.rmtree, tmp, True)
state = os.path.join(tmp, "state")
env = dict(os.environ, ADB2_STATE_DIR=state)
failed = []


def say(*a):
    s = " ".join(str(x) for x in a).replace(serial, "<serial>").replace(os.path.expanduser("~"), "~")
    print(s, flush=True)
    log.write(s + "\n")
    log.flush()


def verdict(what, ok, detail=""):
    say(("PASS " if ok else "FAIL ") + what, detail)
    if not ok:
        failed.append(what)


def run(*args, **kw):
    return subprocess.run(list(args), capture_output=True, timeout=90, env=env, **kw)


def sh(cmd):
    return run("adb", "-s", serial, "shell", cmd).stdout.decode(errors="replace").strip()


def shot(*global_args):
    out = os.path.join(tmp, "shot.png")
    p = run(adb2, "-s", serial, "--json", *global_args, "screenshot", "-o", out)
    v = json.loads(p.stdout)
    say("  shot:", json.dumps({k: v.get(k) for k in ("ok", "via", "fallback_reason", "error", "width", "height", "duration_ms")
                               if v.get(k) is not None}))
    return v


def device_dir():
    with open(os.path.join(state, "secret"), "rb") as f:
        return "/data/local/tmp/adb2-ui-" + hashlib.sha256(f.read()).hexdigest()[:8]


def helpers():
    """Pids of helpers of this run's secret."""
    if not os.path.exists(os.path.join(state, "secret")):
        return []
    return sh(f"pgrep -f '^app_process .*dev.adb2.ui.UiHelper --listen {device_dir()}/'").split()


def wait_helper_route(seconds=20):
    """Shots, far enough apart for the start delay to see a pause, until one is served by it."""
    end = time.time() + seconds
    while time.time() < end:
        time.sleep(6)
        v = shot()
        if v.get("via") == "agent":
            return v
    return v


def dump_ok():
    v = json.loads(run(adb2, "-s", serial, "--json", "ui", "dump").stdout)
    return v.get("ok") is True and v.get("via") == "agent" and "<hierarchy" in json.dumps(v)


def release():
    p = run(adb2, "-s", serial, "--json", "ui", "release")
    say("  release:", p.stdout.decode().strip())


def cleanup():
    if os.path.exists(os.path.join(state, "secret")):
        run(adb2, "-s", serial, "ui", "release")
        sh(f"rm -rf {device_dir()}")


atexit.register(cleanup)  # runs before the temp directory goes (atexit is last in, first out)

say("== cold call, then warm")
sh("input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; input keyevent HOME")
time.sleep(3)
v = shot()
verdict("the cold call is served without the helper", v["ok"] and v["via"] != "agent", v["via"])
v = wait_helper_route()
verdict("a later call is served by the helper", v.get("via") == "agent")
warm = [shot() for _ in range(3)]
verdict("and the calls after it", all(w["via"] == "agent" and "fallback_reason" not in w for w in warm))
first = helpers()
verdict("one helper process", len(first) == 1, str(len(first)))
rc = sh("uiautomator dump /sdcard/host_proof.xml >/dev/null 2>&1; echo $?; rm -f /sdcard/host_proof.xml")
verdict("stock uiautomator dump works after shots", rc == "0", "rc=" + rc)

say("== ui dump before and after a shot, one process")
verdict("ui dump works with the capture helper live", dump_ok())
v = shot()
verdict("a shot after a dump", v["via"] == "agent")
verdict("ui dump works after the shot", dump_ok())
verdict("still the same process", helpers() == first)

say("== ui release, then a shot")
release()
verdict("the helper is gone", helpers() == [])
v = shot()
verdict("the shot comes by another route and says why", v["ok"] and v["via"] != "agent"
        and v.get("fallback_reason", "").startswith("helper capture not used"))
time.sleep(32)  # a background process is spawned at most once per 30 s
v = wait_helper_route()
verdict("the helper is back", v.get("via") == "agent")

say("== a helper that ui dump started (no record): proven by the detached step")
release()
for n in os.listdir(state):
    if n.startswith("flag-"):
        os.remove(os.path.join(state, n))
verdict("ui dump starts a helper", dump_ok())
started = helpers()
v = shot()
verdict("the first shot does not use it", v["via"] != "agent" and "helper" not in v.get("fallback_reason", ""))
v = wait_helper_route()
verdict("a later one does, in the same process", v.get("via") == "agent" and helpers() == started)

say("== a corrupted library is replaced")
release()
lib = sh(f"ls {device_dir()}/ | grep libadb2shot").split()
verdict("one library on the device", len(lib) == 1, str(lib))
path = f"{device_dir()}/{lib[0]}"
good = sh(f"sha256sum < {path}").split()[0]
sh(f"chmod 600 {path}; echo junk > {path}; chmod 444 {path}")
verdict("it is corrupted", sh(f"sha256sum < {path}").split()[0] != good)
v = shot("--via", "agent")
verdict("--via agent replaces it in the call", v.get("ok") is True and v.get("via") == "agent")
verdict("with our bytes", sh(f"sha256sum < {path}").split()[0] == good)
release()
sh(f"chmod 600 {path}; echo junk > {path}; chmod 444 {path}")
time.sleep(32)
shot()  # forgets the record of the released helper
v = wait_helper_route()
verdict("so does the background step", v.get("via") == "agent" and sh(f"sha256sum < {path}").split()[0] == good)

say("== the detached step holds no pipe of the caller")
release()
for n in os.listdir(state):
    if n.startswith("flag-"):
        os.remove(os.path.join(state, n))
t = time.time()
p = run(adb2, "-s", serial, "screenshot")
took = time.time() - t
verdict("a plain shot to a pipe returns without it", p.stdout.startswith(b"\x89PNG") and took < 1.4,
        f"{took:.2f} s, the start delay is 1.5 s")
time.sleep(8)

say("== idle stop, then a shot (over five minutes)")
v = wait_helper_route()
verdict("served by the helper before the wait", v.get("via") == "agent")
time.sleep(310)
verdict("the helper has idled out", helpers() == [])
v = shot()
verdict("the shot after it costs no probe", v["ok"] and v["via"] != "agent" and "helper" not in v.get("fallback_reason", ""))
v = wait_helper_route()
verdict("and the helper is back after it", v.get("via") == "agent")

say("== pixels against stock, through adb2 screenshot (exact.sh: stock/stock bracket, 1-pixel control)")
cand = os.path.join(tmp, "candidate.sh")
with open(cand, "w") as f:
    f.write(f"""#!/bin/sh
o={tmp}/c-out.png
v=$('{adb2}' -s {serial} --json screenshot -o "$o") || exit 1
case $v in *'"via":"agent"'*) cat "$o" ;; *) echo "not the helper: $v" >&2; exit 1 ;; esac
""")
os.chmod(cand, 0o755)
auto = sh("settings get system accelerometer_rotation"), sh("settings get system user_rotation")


def restore():
    for name, val in zip(("accelerometer_rotation", "user_rotation"), auto):
        if val.isdigit():
            sh(f"settings put system {name} {val}")


atexit.register(restore)
launcher = sh("cmd package resolve-activity --brief -a android.intent.action.MAIN"
              " -c android.intent.category.HOME").splitlines()[-1].split("/")[0]
wake = "input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; sleep 1; "
exact = os.path.join(HERE, "..", "screen-ui", "spawn", "exact.sh")
for name, package, cmd in [
    ("home", launcher, wake + "settings put system accelerometer_rotation 0; "
     "settings put system user_rotation 0; input keyevent HOME"),
    ("settings", "com.android.settings", wake + "am start -W -a android.settings.SETTINGS >/dev/null"),
    ("landscape", "com.android.settings", wake + "am start -W -a android.settings.SETTINGS >/dev/null; "
     "settings put system accelerometer_rotation 0; settings put system user_rotation 1"),
]:
    sh(cmd)
    time.sleep(4)
    wait_helper_route()
    d = os.path.join(outdir, name)
    check = f"{os.path.join(HERE, 'front.sh')} {serial} {package}"
    p = subprocess.run([exact, serial, d, str(reps)], capture_output=True, timeout=600,
                       env=dict(env, CANDIDATE=cand, ROUND_CHECK=check))
    say(f"-- {name} (exact.sh rc {p.returncode})\n" + p.stdout.decode() + p.stderr.decode()[-600:])
    rows = [r.split("\t") for r in open(os.path.join(d, "exact.tsv")).read().splitlines()[1:]]

    def field(s, key):
        try:
            return json.loads(s).get(key, -1)
        except ValueError:
            return -1

    valid = [r for r in rows if r[1] == "candidate" and field(r[2], "diff_pixels") == 0]
    neg = [r for r in rows if r[0] == "negative-control"]
    verdict(f"{name}: every round ran, each through the helper", p.returncode == 0)
    verdict(f"{name}: identical in every valid rep", bool(valid) and all(field(r[3], "diff_pixels") == 0 for r in valid),
            f"{len(valid)} valid of {reps}")
    if name == "landscape":
        verdict("landscape: the frames are wider than tall",
                bool(valid) and all(field(r[2], "w") > field(r[2], "h") > 0 for r in valid))
    verdict(f"{name}: the oracle sees one pixel", bool(neg) and field(neg[0][2], "diff_pixels") == 1)
sh("input keyevent HOME")
say("VERDICT", "PASS" if not failed else f"FAIL: {failed}")
sys.exit(1 if failed else 0)
