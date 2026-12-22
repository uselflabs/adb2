#!/usr/bin/env python3
"""Slice 1 of #73 on one device: cmp differentials, warm/cold timings, release and TTL checks.
Notes, not a benchmark claim (no rotated A/B): every number is one run of this script.

  ANDROID_ADB_SERVER_PORT=51xx ADB_USB=0 python3 -I bench/probes/ui-helper/slice1.py SERIAL ADB2 OUTDIR [timed]

The host secret lives in a temp ADB2_STATE_DIR outside the repo and is deleted at the end:
OUTDIR gets only run.log and the XML dumps (.gitignore also refuses any `state/` there).

Differentials bracket the helper dump with a stock dump before and after (a clock tick between two
dumps once made a comparison differ in 7 bytes): a pair counts only when stock-before == stock-after.
Timings run only with the 4th argument `timed`, and each block waits for load1 < 8.
Needs stock `adb` on PATH and a run from the repo (it logs the HEAD sha). Leaves no helper running.
Blocks: bracketed differentials (the verdict also counts DISTINCT screens by their on-screen texts, digits dropped, and wants
at least 4), transitions with a live helper, release then stock, release then dump x20, the ui TTL, a --ttl
reaching a warm helper (both directions), a non-ui op that must not hold the slot, a full helper
(16 authenticated connections: busy, never squatted), a foreign UiAutomation owner left alone, 40
TTL reconnects with the helper's fd count, idle CPU, a helper failure (`other`) giving the slot back for the stock recipe, 10 rounds of 3 parallel releases, and (with `timed`) timings. Every verdict feeds
the last line, `VERDICT`. The secret and the socket name derived from it are never logged.
"""
import hashlib, hmac, json, os, statistics, struct, subprocess, sys, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from client import Conn  # noqa: E402  (the independent Python client of the wire format)

serial, adb2, out = sys.argv[1], sys.argv[2], sys.argv[3]
timed = len(sys.argv) > 4 and sys.argv[4] == "timed"
here = os.path.dirname(os.path.abspath(__file__))
head = subprocess.run(["git", "-C", here, "rev-parse", "HEAD"], capture_output=True).stdout.decode().strip()
# taken before OUTDIR exists, so the run dir itself never counts as a change
dirty = subprocess.run(["git", "-C", here, "status", "--porcelain"], capture_output=True).stdout.decode().strip()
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


def my_secret():
    f = os.path.join(state_dir, "secret")
    return open(f, "rb").read() if os.path.exists(f) else None


def my_dir():
    """This probe's own device directory (the helper derives it from the secret alone), or None."""
    k = my_secret()
    return f"/data/local/tmp/adb2-ui-{hashlib.sha256(k).hexdigest()[:8]}" if k else None


def helpers_running():
    """UiHelper pids of THIS probe's secret only (matched by its abstract name on the cmdline): a
    helper of another session on a shared device is not ours to count, `pidof app_process` also
    lists stock uiautomator and `uiautomator events`."""
    k = my_secret()
    if not k:
        return []
    name = "adb2-ui-" + hmac.new(k, b"adb2-ui-name", hashlib.sha256).hexdigest()[:16]
    return sh(f"for p in $(pidof app_process); do grep -q UiHelper /proc/$p/cmdline 2>/dev/null && grep -q {name} /proc/$p/cmdline 2>/dev/null && echo $p; done").split()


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


verdicts = {}


def verdict(name, good):
    verdicts[name] = bool(good)
    say(f"  -> {name}: {'PASS' if good else 'FAIL'}")


say("head", head, "tree", "dirty" if dirty else "clean", "| load1", os.getloadavg()[0], "serial", serial)
release()
screens = [
    ("settings", "am start -a android.settings.SETTINGS >/dev/null"),
    ("display", "am start -a android.settings.DISPLAY_SETTINGS >/dev/null"),
    ("apps", "am start -a android.settings.APPLICATION_SETTINGS >/dev/null"),
    ("sound", "am start -a android.settings.SOUND_SETTINGS >/dev/null"),
    ("date", "am start -a android.settings.DATE_SETTINGS >/dev/null"),
]
import re
seen = {}


def screen_id(xml):
    """The page, not the moment: the set of on-screen texts with digits dropped. A byte hash once
    counted two copies of the Date page as distinct because the clock ticked between them."""
    return frozenset(re.sub(rb"[0-9]", b"", t) for t in re.findall(rb'text="([^"]+)"', xml))


say("== differential: stock-before / helper / stock-after on each screen (cmp)")
ok = True
for name, act in screens:
    # a fresh Settings task per screen: an intent into a live task once showed the previous page
    sh("am force-stop com.android.settings")
    goto(act)
    same, n, _, tries = bracket(name)
    say(f"  {name}: helper {n} B, {'IDENTICAL to stock before and after' if same else ('stable screen never reached' if same is None else 'DIFFERENT')} (attempt {tries})")
    ok &= bool(same)
    seen.setdefault(screen_id(open(os.path.join(out, f"{name}.stock-before.xml"), "rb").read()), []).append(name)
say(f"  distinct screens (on-screen texts, digits dropped): {len(seen)} of {len(screens)} ({'; '.join('+'.join(v) for v in seen.values())})")
verdict("differential: every screen identical, >= 4 distinct", ok and len(seen) >= 4)
ok = True

tseen = {}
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
    tseen.setdefault(screen_id(s1.stdout), []).append(name)
    a2("ui", "dump")  # helper for the next transition
say(f"  distinct screens across the transitions: {len(tseen)} ({'; '.join('+'.join(v) for v in tseen.values())})")
verdict("transitions: every warm dump identical to stock", ok)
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
verdict("release then dump x20", not fails)
release()

say("== the ui TTL frees the slot while the helper process stays up")
def stock_rc():
    p, _ = run(A + ["shell", "uiautomator dump /sdcard/slice1.xml >/dev/null 2>&1; echo $?"])
    return p.stdout.decode().strip()
release()
a2("ui", "dump", "--ttl", "8")
say("  after dump, helper pids:", helpers_running(), "| stock dump rc while it holds the slot:", stock_rc())
time.sleep(5)
held5 = stock_rc()
say("  at 5 s, helper pids:", helpers_running(), "| stock rc:", held5)
time.sleep(5)
t = time.perf_counter()
rc = stock_rc()
up = helpers_running()
say(f"  at ~10 s (past the 8 s ui TTL): stock dump rc {rc} in {(time.perf_counter()-t)*1000:.0f} ms; helper process still up (own, longer TTL): {up}")
p, ms = a2("ui", "dump")
say(f"  the helper serves again afterwards: rc={p.returncode}, {len(p.stdout)} B, {ms:.0f} ms")
verdict("ui TTL frees the slot, process stays", held5 == "137" and rc == "0" and bool(up) and p.returncode == 0)
release()
say("  after `ui release`: helper pids", helpers_running(), "| stock rc:", stock_rc())

say("== --ttl reaches a warm helper (it rides in the dump request)")
release()
a2("ui", "dump")  # started with the default ui TTL (120 s)
pid0 = helpers_running()
p, _ = a2("--json", "ui", "dump", "--ttl", "2")
warm = json.loads(p.stdout).get("helper")
time.sleep(4.5)
rc_a, pid_a = stock_rc(), helpers_running()
say(f"  default-started helper {pid0}, then a {warm} `ui dump --ttl 2`; 4.5 s later stock rc {rc_a} (0: slot given back), helper {pid_a}")
release()
a2("ui", "dump", "--ttl", "2")
p, _ = a2("--json", "ui", "dump", "--ttl", "600")
warm2 = json.loads(p.stdout).get("helper")
time.sleep(4.5)
rc_b = stock_rc()
say(f"  `--ttl 2`-started helper, then a {warm2} `ui dump --ttl 600`; 4.5 s later stock rc {rc_b} (137: slot still held)")
verdict("--ttl applies to a warm helper, both ways", warm == "warm" and warm2 == "warm" and rc_a == "0" and pid_a == pid0 and rc_b == "137")
release()

secret = open(os.path.join(state_dir, "secret"), "rb").read() if os.path.exists(os.path.join(state_dir, "secret")) else None
sock = "adb2-ui-" + hmac.new(secret, b"adb2-ui-name", hashlib.sha256).hexdigest()[:16] if secret else None


def forward():
    return int(run(A + ["forward", "tcp:0", f"localabstract:{sock}"])[0].stdout.decode().strip())


say("== a non-ui op does not hold the slot (ui clock vs process clock)")
release()
a2("ui", "dump", "--ttl", "2")
pid0 = helpers_running()
port = forward()
c = Conn(port, secret)
answers = []
stop = time.time() + 6


UNKNOWN_OP = 0x7F  # no service: ui is 0x20..0x2f, capture 0x30 (#169)


def pump():
    rid = 100
    while time.time() < stop:
        answers.append(c.call(UNKNOWN_OP, b"", rid=rid)[0])
        rid += 1
        time.sleep(0.3)


th = threading.Thread(target=pump)
th.start()
time.sleep(4.5)
rc = stock_rc()
th.join()
c.s.close()
run(A + ["forward", "--remove", f"tcp:{port}"])
say(f"  helper {pid0} (--ttl 2) got op 0x7f every 0.3 s ({len(answers)} answers, statuses {sorted(set(answers))}); 4.5 s after its last ui op stock rc {rc} (0: slot free); helper {helpers_running()}")
verdict("non-ui ops do not hold the slot", rc == "0" and len(answers) >= 10 and helpers_running() == pid0)
release()

say("== a full helper (16 authenticated connections) answers busy, never squatted")
release()
a2("ui", "dump")
pid0 = helpers_running()
port = forward()
held = [Conn(port, secret) for _ in range(16)]


def env_of(args):
    p, ms = a2("--json", *args)
    v = json.loads(p.stdout)
    v.pop("xml", None)
    return {k: v.get(k) for k in ("ok", "via", "status", "error", "fallback_reason", "released")}, ms


ag, ms_ag = env_of(["--via", "agent", "ui", "dump"])
au, ms_au = env_of(["ui", "dump"])
rl, _ = env_of(["ui", "release"])
rc_full = stock_rc()
say(f"  --via agent ({ms_ag:.0f} ms): {ag}")
say(f"  auto ({ms_au:.0f} ms): {au}")
say(f"  ui release: {rl}")
say(f"  stock rc while full: {rc_full}; helper {helpers_running()}")
for h in held:
    h.s.close()
run(A + ["forward", "--remove", f"tcp:{port}"])
time.sleep(0.5)
rl2, _ = env_of(["ui", "release"])
say(f"  after closing the 16: ui release {rl2}; helpers {helpers_running()}")
ekind = lambda v: (v.get("error") or {}).get("kind")
verdict("full helper: busy on agent and release, auto falls back, never squatted",
        ekind(ag) == "ui_busy" and ag["status"] == 20 and au["via"] == "stock-adb"
        and "too many open connections" in (au["fallback_reason"] or "")
        and ekind(rl) == "ui_busy" and rl.get("released") is None and rl2.get("released") is True
        and not any("squat" in json.dumps(v) for v in (ag, au, rl)))

say("== a foreign UiAutomation owner (stock `uiautomator events`, started here) is left alone")
release()
# no `timeout` wrapper: killing the wrapper orphans the owner, which then holds the slot for the
# rest of the run. /system/bin/uiautomator execs app_process, so $! is the owner itself.
ev = sh("nohup uiautomator events >/dev/null 2>&1 & echo $!")
atexit.register(lambda: sh(f"kill {ev} 2>/dev/null"))
time.sleep(3)
alive = lambda: sh(f"kill -0 {ev} 2>/dev/null && echo yes || echo no")
def kind(args):
    p, _ = a2("--json", *args)
    try:
        v = json.loads(p.stdout)
    except Exception:
        return ("unparsable", p.returncode)
    return (v.get("error", {}).get("kind"), v.get("status"), v.get("via"))
ka, ku, al = kind(["--via", "agent", "ui", "dump"]), kind(["ui", "dump"]), alive()
say("  --via agent:", ka, "| auto:", ku, "| owner alive:", al)
sh(f"kill {ev}")
for _ in range(50):
    if alive() == "no":
        break
    time.sleep(0.1)
time.sleep(1)
p, _ = a2("--json", "ui", "dump")
say("  after the owner is gone: dump rc", p.returncode, "helper", json.loads(p.stdout).get("helper"))
verdict("foreign owner: ui_slot_busy on agent and auto, owner alive", ka[0] == "ui_slot_busy" and ku[0] == "ui_slot_busy" and al == "yes" and p.returncode == 0)
release()

say("== 40 ui-TTL reconnects of one helper: its fd count stays flat (--ttl 1, one dump per cycle)")
a2("ui", "dump", "--ttl", "1")
hp = helpers_running()[0]
def fds():
    return int(sh(f"ls /proc/{hp}/fd | wc -l")), int(sh(f"ls -l /proc/{hp}/fd | grep -c eventfd"))
time.sleep(2.2)
f0 = fds()
say(f"  helper {hp}: cycle 0 (slot given back): fds, eventfds =", f0)
samples, done = [f0], 0
for i in range(1, 41):
    p, _ = a2("--json", "ui", "dump", "--ttl", "1")
    if p.returncode != 0 or json.loads(p.stdout).get("helper") != "warm" or helpers_running() != [hp]:
        say(f"  cycle {i}: rc={p.returncode} helpers={helpers_running()} {p.stdout[:120]!r}")
        break
    time.sleep(2.2)
    samples.append(fds())
    done = i
    if i in (1, 5, 10, 20, 30, 40):
        say(f"  cycle {i}: fds, eventfds =", samples[-1])
say(f"  {done} reconnects on pid {hp}: fds min {min(x[0] for x in samples)} max {max(x[0] for x in samples)}, eventfds max {max(x[1] for x in samples)}")
verdict("40 reconnects, one pid, fds flat", done == 40 and max(x[0] for x in samples) - f0[0] <= 2 and max(x[1] for x in samples) <= f0[1])
release()

say("== idle CPU of a resident helper")
a2("ui", "dump")
pid = helpers_running()[0]


def ticks():
    f = sh(f"cat /proc/{pid}/stat").split(")")[-1].split()
    return int(f[11]) + int(f[12])


t0 = ticks(); time.sleep(5); t1 = ticks(); time.sleep(5); t2 = ticks()
say(f"  pid {pid}: {t1-t0} and {t2-t1} clock ticks (10 ms each) in two idle 5 s windows")
verdict("idle CPU under 1 tick/s", (t2 - t0) <= 10)
release()

say("== a helper failure after UiAutomation connected gives the slot back (the stock recipe then runs)")
release()
w, _ = a2("--json", "--via", "agent", "ui", "dump")
hp = helpers_running()
dump_file = f"{my_dir()}/dump-{hp[0]}.xml" if hp and my_dir() else ""
if w.returncode == 0 and dump_file and sh(f"ls {dump_file} 2>/dev/null") == dump_file:
    # the helper rewrites its own dump file in place, so the directory alone being read-only is
    # not enough to make it fail: remove that exact file too
    d = my_dir()
    try:
        sh(f"rm -f {dump_file}; chmod 500 {d}")
        p, _ = a2("--json", "ui", "dump")
        v = json.loads(p.stdout or b"{}")
        stock_rc = sh("uiautomator dump /sdcard/slice1.xml >/dev/null 2>&1; echo $?")
    finally:
        sh(f"chmod 700 {d}")
    say(f"  auto dump: ok={v.get('ok')} via={v.get('via')} status={v.get('status')} reason={v.get('fallback_reason')!r}")
    say(f"  stock uiautomator right after: rc={stock_rc}")
    verdict("helper `other` frees the slot: auto falls back to a stock run that succeeds",
            v.get("ok") is True and v.get("via") == "stock-adb"
            and "the dumper wrote no file" in (v.get("fallback_reason") or "") and stock_rc == "0")
else:
    say("  setup failed: warm dump rc", w.returncode, "helpers", hp, "dump file", repr(dump_file))
    verdict("helper `other` frees the slot: auto falls back to a stock run that succeeds", False)
release()

say("== three parallel `ui release` at once, 10 rounds: none is an error, and each round's helper is released")
tally = {}
rounds_released = 0
for _ in range(10):
    a2("--via", "agent", "ui", "dump")
    ps = [subprocess.Popen([adb2, "-s", serial, "--json", "ui", "release"], stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL, env=env) for _ in range(3)]
    got = 0
    for q in ps:
        o = q.communicate()[0]
        try:
            v = json.loads(o)
            key = (v.get("ok"), v.get("released"), v.get("status"))
        except ValueError:
            key = ("unparsable", o[:60])
        tally[key] = tally.get(key, 0) + 1
        got += key == (True, True, 0)
    # a release that arrives after another one already ended the helper finds no socket: it is
    # `released:false` (none was running), still ok. Failing (status 14, ok:false) is the bug.
    rounds_released += got >= 1 and not helpers_running()
say("  (ok, released, status) x count:", tally, "| rounds with a released:true and no helper left:", rounds_released)
verdict("30 parallel releases: every one ok (status 0), each round released its helper",
        set(tally) <= {(True, True, 0), (True, False, 0)} and rounds_released == 10)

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
        release(); sh(f"rm -rf {my_dir()}"); time.sleep(0.5)
        zs.append(a2("ui", "dump")[1])
    say("  cold, jar absent (push + start + dump):", stats(zs))
    say("  load1 at end", os.getloadavg()[0])
release()
say("== cleanup: helpers left on device:", helpers_running())
sh("rm -f /sdcard/slice1.xml")
say("VERDICT", "ALL PASS" if all(verdicts.values()) else "FAIL: " + ", ".join(k for k, v in verdicts.items() if not v), f"({sum(verdicts.values())}/{len(verdicts)})")
