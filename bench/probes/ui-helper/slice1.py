#!/usr/bin/env python3
"""Slice 1 of #73 on one device: cmp differentials, warm/cold timings, release and TTL checks.
Notes, not a benchmark claim (no rotated A/B): every number is one run of this script.

  ANDROID_ADB_SERVER_PORT=51xx ADB_USB=0 python3 -I bench/probes/ui-helper/slice1.py SERIAL ADB2 OUTDIR [timed]

Differentials bracket the helper dump with a stock dump before and after (a clock tick between two
dumps once made a comparison differ in 7 bytes): a pair counts only when stock-before == stock-after.
Timings run only with the 4th argument `timed`, and each block waits for load1 < 8.
Needs stock `adb` on PATH. Own ADB2_STATE_DIR under OUTDIR. Leaves no helper running.
"""
import json, os, statistics, subprocess, sys, time

serial, adb2, out = sys.argv[1], sys.argv[2], sys.argv[3]
timed = len(sys.argv) > 4 and sys.argv[4] == "timed"
os.makedirs(out, exist_ok=True)
env = dict(os.environ, ADB2_STATE_DIR=os.path.join(out, "state"))
A = ["adb", "-s", serial]
log = open(os.path.join(out, "run.log"), "w")


def say(*a):
    s = " ".join(str(x) for x in a)
    print(s, flush=True)
    log.write(s + "\n")
    log.flush()


def run(args):
    t = time.perf_counter()
    p = subprocess.run(args, capture_output=True, env=env)
    return p, (time.perf_counter() - t) * 1000


def a2(*args):
    return run([adb2, "-s", serial, *args])


def sh(cmd):
    return run(A + ["shell", cmd])[0].stdout.decode(errors="replace").strip()


def goto(action):
    sh(action)
    time.sleep(2.5)


def helpers_running():
    return sh("pidof app_process").split()


def release():
    p, ms = a2("ui", "release")
    return p.returncode, ms


def save(name, data):
    open(os.path.join(out, name), "wb").write(data)


def wait_load():
    for _ in range(120):
        if os.getloadavg()[0] < 8:
            return os.getloadavg()[0]
        time.sleep(5)
    raise SystemExit("load1 stayed >= 8: no timed numbers taken")


def bracket(name, helper_args=("ui", "dump")):
    """stock, helper, stock; True when stock-before == stock-after == helper."""
    for attempt in range(4):
        release()
        s1, _ = a2("--via", "stock", "ui", "dump")
        h, ms = a2(*helper_args)
        release()
        s2, _ = a2("--via", "stock", "ui", "dump")
        if s1.returncode == 0 and s1.stdout == s2.stdout:
            for tag, p in (("stock-before", s1), ("helper", h), ("stock-after", s2)):
                save(f"{name}.{tag}.xml", p.stdout)
            same = h.returncode == 0 and h.stdout == s1.stdout
            return same, len(h.stdout), ms, attempt + 1
    return None, 0, 0, 4


say("load1", os.getloadavg()[0], "serial", serial)
release()
screens = [
    ("settings", "am start -a android.settings.SETTINGS >/dev/null"),
    ("network", "am start -a android.settings.WIRELESS_SETTINGS >/dev/null"),
    ("apps", "am start -a android.settings.APPLICATION_SETTINGS >/dev/null"),
    ("display", "am start -a android.settings.DISPLAY_SETTINGS >/dev/null"),
]
say("== differential: stock-before / helper / stock-after on each screen (cmp)")
ok = True
for name, act in screens:
    goto(act)
    same, n, _, tries = bracket(name)
    say(f"  {name}: helper {n} B, {'IDENTICAL to stock before and after' if same else ('stable screen never reached' if same is None else 'DIFFERENT')} (attempt {tries})")
    ok &= bool(same)

say("== across transitions: the helper stays up while the screen changes; its warm dump is bracketed by stock dumps")
release()
goto(screens[0][1])
a2("ui", "dump")  # one helper for the whole sequence
for i, (name, act) in enumerate(screens[1:] + [("home", "input keyevent KEYCODE_HOME"), ("settings-again", screens[0][1])]):
    goto(act)
    # stock needs the slot, so bracket manually: stock, then restart-free warm helper dump is impossible;
    # instead: warm dump now, release, stock dump, and compare (screen stability checked by a 2nd stock)
    h, ms = a2("ui", "dump")
    pid_alive = bool(helpers_running())
    release()
    s1, _ = a2("--via", "stock", "ui", "dump")
    s2, _ = a2("--via", "stock", "ui", "dump")
    stable = s1.stdout == s2.stdout
    same = stable and h.stdout == s1.stdout
    save(f"trans{i}-{name}.helper.xml", h.stdout)
    save(f"trans{i}-{name}.stock.xml", s1.stdout)
    say(f"  -> {name}: warm helper dump {ms:.0f} ms ({'warm' if pid_alive else 'cold'}), {len(h.stdout)} B; stock {len(s1.stdout)} B, stock twice stable={stable}: {'IDENTICAL' if same else 'DIFFERENT'}")
    ok &= same
    a2("ui", "dump")  # helper for the next transition
say("  differential verdict:", "ALL IDENTICAL" if ok else "MISMATCH")
release()

say("== release frees the slot")
a2("ui", "dump")
rc, rel_ms = release()
p, ms = run(A + ["shell", "uiautomator dump /sdcard/slice1.xml; echo rc=$?"])
say(f"  release rc={rc} ({rel_ms:.0f} ms incl. process); stock dump issued right after: {p.stdout.decode().strip()!r}; helpers left: {helpers_running()}")
a2("ui", "dump")
p, _ = run(A + ["shell", "uiautomator dump /sdcard/slice1.xml; echo rc=$?"])
say("  while a helper holds the slot, stock gives:", p.stdout.decode().strip().replace("\n", " | "))
release()

say("== TTL: --ttl 8")
a2("ui", "dump", "--ttl", "8")
say("  after dump:", helpers_running())
time.sleep(5)
say("  at 5 s:", helpers_running())
time.sleep(6)
say("  at 11 s (past TTL):", helpers_running())
p, _ = run(A + ["shell", "uiautomator dump /sdcard/slice1.xml; echo rc=$?"])
say("  stock dump after TTL exit:", p.stdout.decode().strip().replace("\n", " | "))

say("== idle CPU of a resident helper")
a2("ui", "dump")
pid = helpers_running()[0]


def ticks():
    f = sh(f"cat /proc/{pid}/stat").split(")")[-1].split()
    return int(f[11]) + int(f[12])


t0 = ticks(); time.sleep(5); t1 = ticks(); time.sleep(5); t2 = ticks()
say(f"  pid {pid}: {t1-t0} and {t2-t1} clock ticks (10 ms each) in two idle 5 s windows")
release()

if timed:
    def stats(xs):
        xs = sorted(xs)
        return f"median {statistics.median(xs):.1f} min {xs[0]:.1f} max {xs[-1]:.1f} (n={len(xs)})"

    say("== timings, host round trip, ms; load1 at start", wait_load())
    a2("ui", "dump")
    say("  warm one-shot `ui dump` (new process, --idle 1000):", stats([a2("ui", "dump")[1] for _ in range(30)]))
    say("  warm one-shot `ui dump --idle 0`:", stats([a2("ui", "dump", "--idle", "0")[1] for _ in range(30)]))
    n = 60
    sv = subprocess.Popen([adb2, "-s", serial, "serve", "--stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
    lat = []
    for i in range(n):
        t = time.perf_counter()
        sv.stdin.write((json.dumps({"jsonrpc": "2.0", "id": i + 1, "method": "ui.dump", "params": {"serial": serial}}) + "\n").encode())
        sv.stdin.flush()
        r = json.loads(sv.stdout.readline())
        lat.append((time.perf_counter() - t) * 1000)
        assert "result" in r, r
    sv.stdin.close(); sv.wait()
    say(f"  serve ui.dump: first {lat[0]:.1f} ms, rest", stats(lat[1:]))
    say("  load1 now", os.getloadavg()[0])
    xs, ys = [], []
    for _ in range(5):
        release(); time.sleep(0.5)
        xs.append(a2("ui", "dump")[1])
        release(); time.sleep(0.5)
        ys.append(a2("--via", "stock", "ui", "dump")[1])
    say("  cold, jar on device: `ui dump` (starts helper):", stats(xs))
    say("  cold, jar on device: stock recipe (interleaved):", stats(ys))
    zs = []
    for _ in range(3):
        release(); sh("rm -rf /data/local/tmp/adb2-ui-*"); time.sleep(0.5)
        zs.append(a2("ui", "dump")[1])
    say("  cold, jar absent (push + start + dump):", stats(zs))
    say("  load1 at end", os.getloadavg()[0])
release()
say("== cleanup: helpers left on device:", helpers_running())
sh("rm -f /sdcard/slice1.xml /sdcard/window_dump.xml")
