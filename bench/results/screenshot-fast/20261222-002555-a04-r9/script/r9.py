#!/usr/bin/env python3
"""perf-auditor runner, PR #171 head 10a272c (round 9), USB A04: cold path after the background-helper change.

usage: r9.py <outdir> <shotdir> <scene> <rounds>
env: ADB (stock), ADB2, SERIAL, ANDROID_ADB_SERVER_PORT, ADB2_AGENT_DIR, AGENT_PATH, STATEROOT, MAX_LOAD (8),
     LOAD_BUDGET_S (total seconds this process may spend waiting for load, default 2700)

One round = four stock shots (S0..S3) around three blocks, block order rotated per round:
  A  cold+b2b:   rm agent on device, fresh ADB2_STATE_DIR; adb2 call 1 (timed), then call 2 issued the moment
                 call 1 returns (timed, cell "b2b"); then wait (untimed) for the detached helper.
  B  cold+after: rm agent, fresh state dir; call 1 (timed); poll until the helper is done: helper_flag_ms = call-1
                 return to the helper's install record appearing (1 ms listdir poll), helper_exit_ms = to the helper
                 process being gone (pgrep). Then call 2 (timed, "after").
  C  nobg:       rm agent, fresh state dir, ADB2_NO_BACKGROUND=1; call 1 and call 2 (timed, back to back).
The warm cell is taken separately with the r5 runner (rotated stock/adb2/pipe/stock_again).
State columns (flags, helper alive) are snapshots taken right after each call returned.
Every candidate writes its PNG to a host file. A block starts only when load1 < MAX_LOAD.
"""
import json, os, subprocess, sys, time, tempfile

out, shots, scene, rounds = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
ADB, ADB2, S = os.environ["ADB"], os.environ["ADB2"], os.environ["SERIAL"]
AP, ROOT = os.environ["AGENT_PATH"], os.environ["STATEROOT"]
MAX_LOAD = float(os.environ.get("MAX_LOAD", "8"))
BUDGET = [float(os.environ.get("LOAD_BUDGET_S", "2700"))]
HELPER_PAT = f"{ADB2} -s {S} screenshot --install-agent-background"
AGENT = os.path.basename(AP)
FOCUS = {"home": "com.sec.android.app.launcher", "settings": "com.android.settings"}[scene]
os.makedirs(out, exist_ok=True); os.makedirs(shots, exist_ok=True)

EXPECT = {  # cell -> (via, fallback_reason prefix or None, agent_pushed or None)
    "coldA": ("stock-adb", "agent-installing-background", None),
    "coldB": ("stock-adb", "agent-installing-background", None),
    # call 2 issued while the helper may still run: stock again (no record yet); native is legal if the helper won the race
    "b2b": ("stock-adb", "agent-installing-background", None),
    "after": ("native", None, False),
    "nobg1": ("stock-adb", "agent-install-deferred", None),
    "nobg2": ("stock-adb", "agent-installing:", None),
}

def load1(): return os.getloadavg()[0]

def sh(cmd):
    return subprocess.run([ADB, "-s", S, "shell", cmd], capture_output=True, text=True).stdout

def ensure_awake():
    st = sh('dumpsys power | grep mWakefulness=; dumpsys window | grep -E "isKeyguardShowing=|mCurrentFocus="')
    if "mWakefulness=Awake" in st and "isKeyguardShowing=false" in st and FOCUS in st:
        return ""
    go = "input keyevent KEYCODE_HOME" if scene == "home" else "am start -W -a android.settings.SETTINGS >/dev/null 2>&1"
    sh(f"input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; sleep 1; {go}; sleep 3")
    return "rewoken"

def gate():
    """load1 < MAX_LOAD; after any wait re-wake the phone and gate again. Returns seconds waited."""
    waited = 0.0
    while True:
        t0 = time.time()
        while load1() >= MAX_LOAD:
            if BUDGET[0] <= 0:
                sys.exit(f"ABORT blocked on load: load1 {load1():.2f} >= {MAX_LOAD}, load budget spent")
            time.sleep(5); BUDGET[0] -= 5
        w = time.time() - t0; waited += w
        if w < 1:
            return round(waited, 1)
        ensure_awake()

def helper_pids():
    return subprocess.run(["pgrep", "-f", HELPER_PAT], capture_output=True, text=True).stdout.split()

def nflags(sd):
    return sum(1 for n in os.listdir(sd) if n.startswith("flag-"))

def wait_helper(sd, base_flags, limit=40.0):
    """From now: ms until a new flag file appears (the install record; 1 ms listdir poll), and ms until no helper
    process is left (pgrep every 5th poll, each pgrep is a fork of a few ms)."""
    t = time.perf_counter(); fms = None; i = 0
    while True:
        el = time.perf_counter() - t
        if fms is None and nflags(sd) > base_flags:
            fms = el * 1e3
        if i % 5 == 0 and not helper_pids():
            if fms is None and nflags(sd) > base_flags:
                fms = (time.perf_counter() - t) * 1e3
            return fms, (time.perf_counter() - t) * 1e3
        if el > limit:
            return fms, -1.0
        i += 1
        time.sleep(0.001)

def rm_agent():
    # list leftovers first (.part of our build, and any other build: a concurrent device user), then remove ours only
    pre = sh(f"ls /data/local/tmp/ | grep adb2-agent | grep -v '^{AGENT}$' ; rm -f /data/local/tmp/{AGENT} /data/local/tmp/{AGENT}.part.*").split()
    return ",".join(pre)

def dev_ls():
    names = sh("ls /data/local/tmp/ | grep adb2-agent || true").split()
    return str(AGENT in names), ",".join(n for n in names if n != AGENT)

def fresh_state():
    return tempfile.mkdtemp(prefix=f"{scene}-", dir=ROOT)

def png(r, n): return os.path.join(shots, f"{scene}-r{r:02d}-{n}.png")

tsv = open(os.path.join(out, f"{scene}.tsv"), "a")
COLS = ["round", "pos", "block", "cell", "ms", "rc", "load1_before", "load1_after", "via", "agent_pushed", "agent_installed",
        "json_duration_ms", "flags_after", "helper_alive_after", "fallback_reason", "agent_on_device", "other_agent_files",
        "pre_rm_listing", "helper_flag_ms", "helper_exit_ms", "gate_wait_s", "check", "note"]
if tsv.tell() == 0:
    tsv.write("\t".join(COLS) + "\n")

def row(**k):
    k.setdefault("ms", 0.0)
    vals = []
    for c in COLS:
        v = k.get(c, "")
        if isinstance(v, float): v = f"{v:.2f}"
        vals.append(str(v).replace("\t", " ").replace("\n", " "))
    tsv.write("\t".join(vals) + "\n"); tsv.flush()

def adb2(r, cell, sd, extra_env=None):
    env = dict(os.environ, ADB2_STATE_DIR=sd)
    if extra_env: env.update(extra_env)
    j = os.path.join(shots, f"{scene}-r{r:02d}-{cell}.json")
    with open(j, "wb") as fo:
        lb = load1(); t = time.perf_counter()
        rr = subprocess.run([ADB2, "-s", S, "--json", "screenshot", "-o", png(r, cell)], stdout=fo, stderr=subprocess.PIPE, env=env)
        ms = (time.perf_counter() - t) * 1e3
    fl = nflags(sd); la = load1()
    return dict(ms=ms, rc=rr.returncode, lb=lb, la=la, fl=fl, j=j, stderr=rr.stderr[:200])

def finish(r, pos, block, cell, c, alive="", **extra):
    try:
        js = json.loads(open(c["j"]).read().strip().splitlines()[-1])
    except Exception as e:
        js = {"fallback_reason": f"NO JSON {e} {c['stderr']!r}"}
    via, reason, pushed = js.get("via", ""), js.get("fallback_reason") or "", js.get("agent_pushed", "")
    ev, er, ep = EXPECT[cell]
    ok = c["rc"] == 0 and js.get("ok") is True and via == ev and (er is None or reason.startswith(er)) and (ep is None or pushed is ep)
    row(round=r, pos=pos, block=block, cell=cell, ms=c["ms"], rc=c["rc"], load1_before=f"{c['lb']:.2f}", load1_after=f"{c['la']:.2f}",
        via=via, agent_pushed=pushed, agent_installed=js.get("agent_installed", ""), json_duration_ms=js.get("duration_ms", ""),
        flags_after=c["fl"], helper_alive_after=alive, fallback_reason=reason, check="ok" if ok else "UNEXPECTED", **extra)

def stock(r, name):
    gw = gate()
    with open(png(r, name), "wb") as fo:
        lb = load1(); t = time.perf_counter()
        rr = subprocess.run([ADB, "-s", S, "exec-out", "screencap", "-p"], stdout=fo, stderr=subprocess.PIPE)
        ms = (time.perf_counter() - t) * 1e3
    row(round=r, pos="", block="-", cell=name, ms=ms, rc=rr.returncode, load1_before=f"{lb:.2f}", load1_after=f"{load1():.2f}",
        gate_wait_s=gw, check="ok" if rr.returncode == 0 else "UNEXPECTED", note=rr.stderr.decode(errors="replace")[:200])

def block_A(r, pos):
    pre = rm_agent(); sd = fresh_state(); gw = gate()
    c1 = adb2(r, "coldA", sd)
    a1 = str(bool(helper_pids()))
    c2 = adb2(r, "b2b", sd)
    a2 = str(bool(helper_pids()))
    fms, ems = wait_helper(sd, c2["fl"])
    finish(r, pos, "A", "coldA", c1, a1, gate_wait_s=gw, pre_rm_listing=pre)
    finish(r, pos, "A", "b2b", c2, a2, helper_flag_ms=f"{fms:.1f}" if fms is not None else "none",
           helper_exit_ms=f"{ems:.1f}", note="helper_*_ms measured from b2b's return")
    ond, other = dev_ls()
    row(round=r, pos=pos, block="A", cell="A-end", flags_after=nflags(sd), agent_on_device=ond, other_agent_files=other)

def block_B(r, pos):
    pre = rm_agent(); sd = fresh_state(); gw = gate()
    c1 = adb2(r, "coldB", sd)
    a1 = str(bool(helper_pids()))
    fms, ems = wait_helper(sd, c1["fl"])
    fl_h = nflags(sd)
    gw2 = gate()
    c2 = adb2(r, "after", sd)
    finish(r, pos, "B", "coldB", c1, a1, gate_wait_s=gw, pre_rm_listing=pre,
           helper_flag_ms=f"{fms:.1f}" if fms is not None else "none", helper_exit_ms=f"{ems:.1f}",
           note=f"helper_*_ms from coldB's return; flags after helper {fl_h}")
    finish(r, pos, "B", "after", c2, gate_wait_s=gw2)
    ond, other = dev_ls()
    row(round=r, pos=pos, block="B", cell="B-end", flags_after=nflags(sd), agent_on_device=ond, other_agent_files=other)

def block_C(r, pos):
    pre = rm_agent(); sd = fresh_state(); gw = gate()
    nb = {"ADB2_NO_BACKGROUND": "1"}
    c1 = adb2(r, "nobg1", sd, nb)
    a1 = str(bool(helper_pids()))
    c2 = adb2(r, "nobg2", sd, nb)
    a2 = str(bool(helper_pids()))
    finish(r, pos, "C", "nobg1", c1, a1, gate_wait_s=gw, pre_rm_listing=pre)
    finish(r, pos, "C", "nobg2", c2, a2)
    ond, other = dev_ls()
    row(round=r, pos=pos, block="C", cell="C-end", flags_after=nflags(sd), agent_on_device=ond, other_agent_files=other)

blocks = [block_A, block_B, block_C]
for r in range(-1, rounds):   # round -1: warmup, kept in the tsv, excluded from stats
    wake = ensure_awake()
    if wake: row(round=r, cell="wake", note=wake)
    k = r % 3
    order = blocks[k:] + blocks[:k]
    stock(r, "S0")
    for i, b in enumerate(order):
        b(r, i)
        stock(r, f"S{i+1}")
print(f"{scene}: done, budget left {BUDGET[0]:.0f} s")
