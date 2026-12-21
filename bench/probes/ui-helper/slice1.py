#!/usr/bin/env python3
"""Slice 1 of #73 on one device: cmp differentials, warm/cold timings, release and TTL checks.
Notes, not a benchmark claim (no rotated A/B): every number is one run of this script.

  ANDROID_ADB_SERVER_PORT=51xx ADB_USB=0 python3 -I bench/probes/ui-helper/slice1.py SERIAL ADB2 OUTDIR [timed]

The host secret lives in a temp ADB2_STATE_DIR outside the repo and is deleted at the end:
OUTDIR gets only run.log and the XML dumps (.gitignore also refuses any `state/` there).

Differentials bracket the helper dump with a stock dump before and after (a clock tick between two
dumps once made a comparison differ in 7 bytes): a pair counts only when stock-before == stock-after.
Timings run only with the 4th argument `timed`, and each block waits for load1 < 8.
Needs stock `adb` on PATH. Leaves no helper running. Blocks: bracketed differentials (the verdict also
counts DISTINCT screens by hash and wants at least 4), transitions with a live helper, release then
stock, release then dump x20, a foreign UiAutomation owner left alone, the ui TTL, 40 TTL
reconnects with the helper's fd count, idle CPU, and (with `timed`) timings.
"""
import json, os, statistics, subprocess, sys, time

serial, adb2, out = sys.argv[1], sys.argv[2], sys.argv[3]
timed = len(sys.argv) > 4 and sys.argv[4] == "timed"
os.makedirs(out, exist_ok=True)
import shutil, tempfile
state_dir = tempfile.mkdtemp(prefix="adb2-ui-probe-state-")
env = dict(os.environ, ADB2_STATE_DIR=state_dir)
import atexit
atexit.register(shutil.rmtree, state_dir, True)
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
    ("display", "am start -a android.settings.DISPLAY_SETTINGS >/dev/null"),
    ("apps", "am start -a android.settings.APPLICATION_SETTINGS >/dev/null"),
    ("sound", "am start -a android.settings.SOUND_SETTINGS >/dev/null"),
    ("date", "am start -a android.settings.DATE_SETTINGS >/dev/null"),
]
import hashlib
seen = {}
say("== differential: stock-before / helper / stock-after on each screen (cmp)")
ok = True
for name, act in screens:
    goto(act)
    same, n, _, tries = bracket(name)
    say(f"  {name}: helper {n} B, {'IDENTICAL to stock before and after' if same else ('stable screen never reached' if same is None else 'DIFFERENT')} (attempt {tries})")
    ok &= bool(same)
    seen[hashlib.sha256(open(os.path.join(out, f"{name}.stock-before.xml"), "rb").read()).hexdigest()] = name
say(f"  distinct screens by content hash: {len(seen)} of {len(screens)} ({', '.join(seen.values())})")
ok &= len(seen) >= 4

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
    if h.returncode != 0 or not h.stdout:
        say(f"  !! {name}: helper dump rc={h.returncode} stderr={h.stderr.decode(errors='replace').strip()!r}")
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

say("== release then dump, 20 times (a dump right after a release must start a fresh helper)")
a2("ui", "dump")
fails = []
for i in range(20):
    rc, _ = release()
    p, ms = a2("--json", "--via", "agent", "ui", "dump")
    try:
        v = json.loads(p.stdout)
    except Exception:
        v = {}
    if rc != 0 or p.returncode != 0 or not v.get("ok") or v.get("helper") != "started":
        fails.append((i, rc, p.returncode, p.stdout[:200]))
say(f"  failures: {len(fails)}/20", fails[:3])
release()

say("== the ui TTL frees the slot while the helper process stays up")
def stock_rc():
    p, _ = run(A + ["shell", "uiautomator dump /sdcard/slice1.xml >/dev/null 2>&1; echo $?"])
    return p.stdout.decode().strip()
release()
a2("ui", "dump", "--ttl", "8")
say("  after dump, helper pids:", helpers_running(), "| stock dump rc while it holds the slot:", stock_rc())
time.sleep(5)
say("  at 5 s, helper pids:", helpers_running(), "| stock rc:", stock_rc())
time.sleep(5)
t = time.perf_counter()
rc = stock_rc()
say(f"  at ~10 s (past the 8 s ui TTL): stock dump rc {rc} in {(time.perf_counter()-t)*1000:.0f} ms; helper process still up (own, longer TTL): {helpers_running()}")
p, ms = a2("ui", "dump")
say(f"  the helper serves again afterwards: rc={p.returncode}, {len(p.stdout)} B, {ms:.0f} ms")
release()
say("  after `ui release`: helper pids", helpers_running(), "| stock rc:", stock_rc())

say("== a foreign UiAutomation owner (stock `uiautomator events`, started here) is left alone")
release()
sh("rm -f /data/local/tmp/slice1-ev.pid; (timeout 60 uiautomator events >/dev/null 2>&1 & echo $! > /data/local/tmp/slice1-ev.pid)")
time.sleep(3)
ev = sh("cat /data/local/tmp/slice1-ev.pid")
alive = lambda: sh(f"kill -0 {ev} 2>/dev/null && echo yes || echo no")
def kind(args):
    p, _ = a2("--json", *args)
    try:
        v = json.loads(p.stdout)
    except Exception:
        return ("unparsable", p.returncode)
    return (v.get("error", {}).get("kind"), v.get("status"), v.get("via"))
say("  --via agent:", kind(["--via", "agent", "ui", "dump"]), "| auto:", kind(["ui", "dump"]), "| owner alive:", alive())
sh(f"kill {ev}; rm -f /data/local/tmp/slice1-ev.pid")
time.sleep(1.5)
p, _ = a2("--json", "ui", "dump")
say("  after the owner is gone: dump rc", p.returncode, "helper", json.loads(p.stdout).get("helper"))
release()

say("== 40 ui-TTL reconnects of one helper: its fd count stays flat (--ttl 1, one dump per cycle)")
a2("ui", "dump", "--ttl", "1")
hp = helpers_running()[0]
def fds():
    return int(sh(f"ls /proc/{hp}/fd | wc -l")), int(sh(f"ls -l /proc/{hp}/fd | grep -c eventfd"))
time.sleep(2.2)
say(f"  helper {hp}: cycle 0 (slot given back): fds, eventfds =", fds())
for i in range(1, 41):
    p, _ = a2("--json", "ui", "dump", "--ttl", "1")
    if p.returncode != 0 or hp not in helpers_running():
        say(f"  cycle {i}: rc={p.returncode} helper alive={hp in helpers_running()} {p.stdout[:120]!r}")
        break
    time.sleep(2.2)
    if i in (1, 5, 10, 20, 30, 40):
        say(f"  cycle {i}: fds, eventfds =", fds())
release()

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
