#!/usr/bin/env python3
"""Agent-loop demo driver (issue #14): realistic agent flows, three variants, same session.

Variants (all talk to ONE private adb server, one device):
  stock  stock adb CLI, one process per adb call (what an agent does today)
  cli    `adb2` as a drop-in: the same commands with the adb2 binary (native or passthrough per call)
  serve  one `adb2 serve --stdio` session per flow run (cold: spawn + device list + agent open are
         inside the timed region). Uses the device-list cache, agent.getprop, agent.exec,
         agent.read_file, shell v2; independent requests are pipelined in one write.
  warm   like serve, but the session was opened before the timed region and is reused across runs
         (what a resident consumer sees). Reported separately, never mixed into `serve`.

Flows: `settings` (device info, screenshot, UI dump, tap, wait, screenshot, home) and `trial`
(a benchmark-trial loop: push config, force-stop, logcat -c, am start, keyevent, poll marker,
collect, pull result, thermal + battery before/after).

Every step is verified (PNG header + IHDR size, UI node present, focus changed, file hashes, marker
line) AFTER its timer stops; a run whose check fails is recorded invalid and excluded.

Usage (run.sh sets the environment):
  agent_loop.py run    <outdir> <flow> <repeats> <variants,comma> [--verify-only]
Env: ADB_BENCH_SERIAL, ANDROID_ADB_SERVER_PORT (refuses 5037), ADB_BIN (stock), ADB2_BIN, ADB2_AGENT_DIR
"""
import base64
import hashlib
import html
import json
import os
import re
import struct
import subprocess
import sys
import tempfile
import time

SERIAL = os.environ.get("ADB_BENCH_SERIAL", "")
PORT = os.environ.get("ANDROID_ADB_SERVER_PORT", "")
STOCK = os.environ.get("ADB_BIN", "adb")
ADB2 = os.environ.get("ADB2_BIN", "target/release/adb2")
REDACT = bool(os.environ.get("AGENT_LOOP_REDACT"))  # physical device: keep no property values
POLL_S = 0.2  # host-side sleep between polls: identical in every variant
POLL_TIMEOUT_S = 25
SETTINGS = "com.android.settings"
SETTINGS_ACT = "com.android.settings/.Settings"
DEVDIR = "/data/local/tmp/adb2-agent-loop"
MARKER = "Displayed com.android.settings/.Settings"
TAG = "ActivityTaskManager:I"
TIMEOUT = 40  # per process, seconds


def now():
    return time.perf_counter_ns()


class Fail(Exception):
    pass


# ----------------------------------------------------------------------------- backends
class Cli:
    """stock or adb2 CLI. One subprocess per call; `procs` counts them (adb2 passthrough execs
    stock in place on unix, so it is still one process)."""

    def __init__(self, binary, label):
        self.bin, self.label = binary, label
        self.procs = 0
        self.routes = []  # per call: native | stock-adb | stock
        self.env = dict(os.environ, ANDROID_SERIAL=SERIAL)
        self.env.pop("ADB_SERVER_SOCKET", None)
        self.env.pop("ANDROID_ADB_SERVER_ADDRESS", None)
        self.env["ADB2_STOCK_ADB"] = STOCK_PATH

    def _run(self, args, stdin=None):
        self.procs += 1
        vf = None
        env = self.env
        if self.label == "cli":
            vf = tempfile.NamedTemporaryFile(delete=False)
            vf.close()
            env = dict(env, ADB2_VIA_LOG=vf.name)
        r = subprocess.run([self.bin, "-s", SERIAL] + args, capture_output=True, env=env,
                           timeout=TIMEOUT, input=stdin)
        if vf:
            self.routes.append((open(vf.name).read().split() or ["?"])[0])
            os.unlink(vf.name)
        else:
            self.routes.append("stock")
        return r

    # --- API shared with Serve
    def start(self):
        return None

    def devices(self):
        r = self._run(["devices"])
        return [l.split("\t")[0] for l in r.stdout.decode().splitlines()[1:] if "\t" in l]

    def sh(self, cmd):  # shell string, pipes allowed
        r = self._run(["shell", cmd])
        return r.stdout, r.returncode

    def x(self, argv):  # argv, no shell syntax needed
        return self.sh(" ".join(argv))

    def exec_out(self, argv):
        r = self._run(["exec-out"] + argv)
        return r.stdout, r.returncode

    def getprops(self, names):
        return [self.sh(f"getprop {n}")[0].decode().strip() for n in names]

    def read_file(self, path):
        r = self._run(["exec-out", "cat", path])
        return r.stdout

    def push(self, local, remote):
        r = self._run(["push", local, remote])
        if r.returncode:
            raise Fail("push: " + r.stderr.decode())

    def pull(self, remote, local):
        r = self._run(["pull", remote, local])
        if r.returncode:
            raise Fail("pull: " + r.stderr.decode())

    def logcat(self, args):
        r = self._run(["logcat"] + args)
        return r.stdout, r.returncode

    def many(self, reqs):  # sequential, as a stock-adb agent does it
        return [getattr(self, k)(*a) for k, a in reqs]

    def close(self):
        pass


class Serve:
    """One `adb2 serve --stdio` process."""

    def __init__(self, label):
        self.label = label
        self.procs = 0
        self.routes = []
        self.child = None
        self.id = 0

    def start(self):
        env = dict(os.environ, ANDROID_SERIAL=SERIAL)
        for k in ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS"):
            env.pop(k, None)
        env["ADB2_STOCK_ADB"] = STOCK_PATH
        self.child = subprocess.Popen([ADB2, "serve", "--stdio"], stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, env=env)
        self.procs += 1

    def _send(self, method, params):
        self.id += 1
        self.child.stdin.write((json.dumps({"jsonrpc": "2.0", "id": self.id, "method": method,
                                            "params": params}) + "\n").encode())
        return self.id

    def _recv(self, want):
        line = self.child.stdout.readline()
        if not line:
            raise Fail("serve closed its stdout")
        r = json.loads(line)
        if r.get("id") != want:
            raise Fail(f"serve out of order: want {want} got {r.get('id')}")
        if "error" in r:
            raise Fail(f"serve error: {r['error']}")
        return r["result"]

    def _call(self, method, params, label=None):
        i = self._send(method, params)
        self.child.stdin.flush()
        res = self._recv(i)
        self.routes.append(label or (res.get("via", "serve") if isinstance(res, dict) else "serve"))
        return res

    @staticmethod
    def _out(res):
        if "stdout_b64" in res:
            return base64.b64decode(res["stdout_b64"])
        return res["stdout"].encode()

    BIG = {"max_output_bytes": 16 * 1024 * 1024, "timeout_ms": 30000}

    def devices(self):
        res = self._call("devices", {}, "serve-cache")
        return [d["serial"] for d in res]

    def sh(self, cmd):
        res = self._call("shell", dict(self.BIG, command=cmd))
        return self._out(res), res["exit"]

    def x(self, argv):
        res = self._call("agent.exec", dict(self.BIG, argv=argv))
        return self._out(res), res["exit"]

    def exec_out(self, argv):
        return self.x(argv)

    def getprops(self, names):
        res = self._call("getprop", {"names": names})
        return res["values"]

    def read_file(self, path):
        res = self._call("agent.read_file", {"path": path})
        return base64.b64decode(res["data_b64"]) if "data_b64" in res else res["text"].encode()

    def push(self, local, remote):  # no native sync in serve yet: emulated through shell v2
        b = base64.b64encode(open(local, "rb").read()).decode()
        res = self._call("shell", {"command": f"echo {b} | base64 -d > {remote}"}, "shell-v2(b64 push emulation)")
        if res["exit"] != 0:
            raise Fail("push emulation: " + res["stderr"])

    def pull(self, remote, local):
        data = self.read_file(remote)
        open(local, "wb").write(data)

    def logcat(self, args):
        return self.sh("logcat " + " ".join(args))

    def many(self, reqs):
        """Pipeline: write every request, then read the replies in order."""
        ids = []
        for k, a in reqs:
            ids.append((k, a, self._send(*self._wire(k, a))))
        self.child.stdin.flush()
        out = []
        for k, a, i in ids:
            res = self._recv(i)
            self.routes.append(res.get("via", "serve") if isinstance(res, dict) else "serve")
            out.append(self._unwire(k, res))
        return out

    def _wire(self, k, a):
        if k == "getprops":
            return "getprop", {"names": a[0]}
        if k == "x":
            return "agent.exec", dict(self.BIG, argv=a[0])
        if k == "sh":
            return "shell", dict(self.BIG, command=a[0])
        raise Fail("many: unsupported " + k)

    def _unwire(self, k, res):
        if k == "getprops":
            return res["values"]
        return self._out(res), res["exit"]

    def close(self):
        if self.child:
            try:
                self.child.stdin.close()
                self.child.wait(timeout=5)
            except Exception:
                self.child.kill()
            self.child = None


# ----------------------------------------------------------------------------- step recorder
class Run:
    def __init__(self, backend):
        self.b = backend
        self.steps = []
        self.facts = {}

    def step(self, name, fn):
        p0, r0 = self.b.procs, len(self.b.routes)
        t = now()
        out = fn()
        ns = now() - t
        self.steps.append({"name": name, "ns": ns, "procs": self.b.procs - p0,
                           "calls": len(self.b.routes) - r0,
                           "routes": sorted(set(self.b.routes[r0:])) or ["-"],
                           })
        return out

    def poll(self, name, cmd_fn, pred):
        """Poll until pred(output) is true. Returns the last output; records the poll count, the
        wall time of every poll call and the processes the polls spawned (a poll is not a step:
        its count depends on how fast the device is, so it is reported separately)."""
        t0 = time.time()
        n = 0
        while True:
            p0, t = self.b.procs, now()
            out = cmd_fn()
            self.facts.setdefault("poll_ns", []).append(now() - t)
            self.facts["poll_procs"] = self.facts.get("poll_procs", 0) + self.b.procs - p0
            n += 1
            if pred(out):
                self.facts[name + "_polls"] = n
                return out
            if time.time() - t0 > POLL_TIMEOUT_S:
                raise Fail(f"{name}: not satisfied after {n} polls")
            time.sleep(POLL_S)


# ----------------------------------------------------------------------------- verification helpers
def png_dims(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise Fail("not a PNG")
    return struct.unpack(">II", data[16:24])


def focus_of(out):
    m = re.search(rb"mCurrentFocus=Window\{\S+ \S+ (\S+?)\}", out)
    return m.group(1).decode() if m else None


def find_node(xml, text):
    for m in re.finditer(r'<node [^>]*?text="([^"]*)"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', xml):
        if html.unescape(m.group(1)) == text:
            x1, y1, x2, y2 = map(int, m.groups()[1:])
            return (x1 + x2) // 2, (y1 + y2) // 2
    return None


INFO_PROPS = ["ro.product.model", "ro.product.manufacturer", "ro.build.version.release",
              "ro.build.version.sdk", "ro.product.cpu.abi"]


# ----------------------------------------------------------------------------- flows
def setup(stock, flow, ctx=None):
    """Untimed, identical for every variant, always via stock adb: known starting state. The trial
    flow starts from a RUNNING Settings (its pid is recorded) with a logcat buffer that already holds
    one marker line, so a no-op force-stop / logcat -c / am start is detected."""
    stock.sh(f"am force-stop {SETTINGS}; input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; "
             f"input keyevent KEYCODE_HOME; mkdir -p {DEVDIR}; rm -f {DEVDIR}/*")
    deadline = time.time() + 15
    while time.time() < deadline:  # wait for the launcher to hold focus: no race with the next run
        f = focus_of(stock.sh("dumpsys window | grep mCurrentFocus")[0])
        if f and "Settings" not in f:
            if ctx is not None:
                ctx.setdefault("home", f)  # whatever holds focus on HOME here: the run must end on it
            break
        time.sleep(0.2)
    else:
        raise Fail("setup: the home screen never took focus")
    if flow == "trial":
        stock.sh(f"logcat -c; am start -n {SETTINGS_ACT}")
        deadline = time.time() + 15
        while time.time() < deadline:
            pid = stock.sh(f"pidof {SETTINGS}")[0].decode().strip()
            if pid and MARKER.encode() in stock.logcat(["-d", "-s", TAG])[0]:
                ctx["pid_before"] = pid
                return
            time.sleep(0.2)
        raise Fail("setup: Settings did not start")


def settings_flow(b, ctx):
    r = Run(b)
    sh = b.sh
    devs = r.step("devices", lambda: _open(b))
    if SERIAL not in devs:
        raise Fail(f"{SERIAL} not in devices: {devs}")
    info_raw = r.step("info (10 reads)", lambda: b.many(_info_reqs(b)))
    info = _parse_info(b, info_raw)
    r.facts["info"] = {"redacted": True} if REDACT else info
    r.step("launch Settings", lambda: _launch(r, b))
    foc1 = r.facts["focus_launch"]
    shot1 = r.step("screenshot #1", lambda: b.exec_out(["screencap", "-p"])[0])
    xml_path = f"{DEVDIR}/ui.xml"

    def dump():
        out, rc = b.x(["uiautomator", "dump", xml_path])
        if rc != 0:
            raise Fail("uiautomator dump failed: " + out.decode(errors="replace"))
        xml = b.read_file(xml_path).decode()
        return find_node(xml, "Network & internet"), xml

    xy, xml = r.step("UI dump + find node", dump)
    if not xy:
        raise Fail("node 'Network & internet' not found")
    r.step("tap node", lambda: b.x(["input", "tap", str(xy[0]), str(xy[1])]))
    out = r.step("wait next screen", lambda: r.poll(
        "next", lambda: sh("dumpsys window | grep mCurrentFocus")[0],
        lambda o: (focus_of(o) or foc1) != foc1 and "Settings" in (focus_of(o) or "")))
    foc2 = focus_of(out)
    shot2 = r.step("screenshot #2", lambda: b.exec_out(["screencap", "-p"])[0])

    def home():
        b.x(["input", "keyevent", "KEYCODE_HOME"])
        return r.poll("home", lambda: sh("dumpsys window | grep mCurrentFocus")[0],
                      lambda o: "Settings" not in (focus_of(o) or "Settings"))

    homeout = r.step("return home", home)
    # ---- verification (outside timing)
    d1, d2 = png_dims(shot1), png_dims(shot2)
    if d1 != d2 or d1 != ctx["size"]:
        raise Fail(f"PNG dims {d1} {d2} != wm size {ctx['size']}")
    if len(shot1) < 20000 or len(shot2) < 20000 or hashlib.sha256(shot1).digest() == hashlib.sha256(shot2).digest():
        raise Fail("screenshots too small or identical")
    if "Settings" not in foc1 or foc2 == foc1:
        raise Fail(f"focus did not move: {foc1} -> {foc2}")
    if focus_of(homeout) != ctx["home"]:
        raise Fail(f"not back on the home screen: {focus_of(homeout)} != {ctx['home']}")
    if ctx.get("ref_info") is not None and _stable(info) != ctx["ref_info"]:
        raise Fail(f"info differs from stock: {_stable(info)} vs {ctx['ref_info']}")
    r.facts["focus_next"] = foc2
    r.facts["png_bytes"] = [len(shot1), len(shot2)]
    return r


def _open(b):
    """First step of a flow. For a cold serve session the spawn (and the device-list cache fill) is inside it."""
    if isinstance(b, Serve) and b.child is None:
        b.start()
    return b.devices()


def _info_reqs(b):
    reqs = [("getprops", (INFO_PROPS,))] if isinstance(b, Serve) else \
        [("sh", (f"getprop {n}",)) for n in INFO_PROPS]
    reqs += [("x", (["wm", "size"],)), ("x", (["wm", "density"],)), ("x", (["dumpsys", "battery"],)),
             ("sh", ("dumpsys window | grep mCurrentFocus",)),
             ("x", (["settings", "get", "secure", "default_input_method"],))]
    return reqs


def _parse_info(b, raw):
    if isinstance(b, Serve):
        props, rest = raw[0], raw[1:]
    else:
        props, rest = [o[0].decode().strip() for o in raw[:5]], raw[5:]
    size, dens, batt, foc, ime = rest
    m = re.search(rb"Physical size: (\d+)x(\d+)", size[0])
    lvl = re.search(rb"level: (\d+)", batt[0])
    if not (m and lvl and focus_of(foc[0])):
        raise Fail("info: unparsable wm/battery/focus output")
    return {"model": props[0], "manufacturer": props[1], "release": props[2], "sdk": props[3],
            "abi": props[4], "size": [int(m.group(1)), int(m.group(2))],
            "density": int(re.search(rb"(\d+)", dens[0]).group(1)), "battery": int(lvl.group(1)),
            "focus": focus_of(foc[0]), "ime": ime[0].decode().strip()}


def _stable(info):  # fields that cannot change between runs
    return {k: v for k, v in info.items() if k not in ("battery", "focus")}


def _launch(r, b):
    b.x(["am", "start", "-n", SETTINGS_ACT])
    out = r.poll("launch", lambda: b.sh("dumpsys window | grep mCurrentFocus")[0],
                 lambda o: "com.android.settings/" in (focus_of(o) or ""))
    r.facts["focus_launch"] = focus_of(out)


def check_trial_effects(pid_before, pid_after, collected):
    """A variant whose force-stop, logcat -c or am start did nothing must not pass: the app must be
    a NEW process, and since logcat -c ran after the app was already up once (setup), exactly one
    `Displayed` line may be in the buffer."""
    if not pid_before:
        raise Fail("setup: Settings was not running before the trial")
    if not pid_after:
        raise Fail("app not running after the trial")
    if pid_after == pid_before:
        raise Fail(f"same pid {pid_before} before and after: force-stop/am start did nothing")
    n = collected.count(MARKER.encode())
    if n != 1:
        raise Fail(f"{n} marker lines in the collected logcat, expected exactly 1 (logcat -c did nothing, or the app never started)")


CONFIG_BYTES = (b'{"trial":1,"warmup":3,"iterations":20,"note":"fixture config"}\n' * 32)


def trial_flow(b, ctx):
    r = Run(b)
    cfg = ctx["cfg_path"]
    cfg_sha = hashlib.sha256(CONFIG_BYTES).hexdigest()
    snaps = {}

    def snap(tag):
        def f():
            batt = b.x(["dumpsys", "battery"])[0]
            therm = b.x(["dumpsys", "thermalservice"])[0]
            snaps[tag] = (batt, therm)
        return f

    devs = r.step("devices", lambda: _open(b))
    if SERIAL not in devs:
        raise Fail(f"{SERIAL} not in devices: {devs}")
    r.step("before: battery + thermal", snap("before"))
    r.step("push config", lambda: b.push(cfg, f"{DEVDIR}/config.json"))
    r.step("force-stop", lambda: b.x(["am", "force-stop", SETTINGS]))
    r.step("logcat -c", lambda: b.logcat(["-c"]))
    r.step("am start", lambda: b.x(["am", "start", "-n", SETTINGS_ACT]))
    # app-bound from here: `input` is slow while the app launches, and the marker needs the app
    r.step("input keyevent", lambda: b.x(["input", "keyevent", "KEYCODE_DPAD_DOWN"]))
    last = r.step("wait for marker (app-bound)", lambda: r.poll(
        "marker", lambda: b.logcat(["-d", "-s", TAG])[0], lambda o: MARKER.encode() in o))
    collected = r.step("logcat -d -s TAG", lambda: b.logcat(["-d", "-s", TAG])[0])
    r.step("write result file (stand-in for the app)",
           lambda: b.sh(f"logcat -d -s {TAG} > {DEVDIR}/result.txt"))
    local_res = os.path.join(ctx["tmp"], f"result-{b.label}.txt")
    r.step("pull result file", lambda: b.pull(f"{DEVDIR}/result.txt", local_res))
    r.step("after: battery + thermal", snap("after"))
    # ---- verification (outside timing)
    pid_after = Cli(STOCK_PATH, "stock").sh(f"pidof {SETTINGS}")[0].decode().strip()
    dev_sha = b.sh(f"sha256sum {DEVDIR}/config.json")[0].decode().split()[0]
    if dev_sha != cfg_sha:
        raise Fail("pushed config differs on device")
    check_trial_effects(ctx.get("pid_before"), pid_after, collected)
    if MARKER.encode() not in last:
        raise Fail("marker missing from the polled logcat")
    pulled = open(local_res, "rb").read()
    if MARKER.encode() not in pulled:
        raise Fail("pulled result lacks the marker")
    for tag in ("before", "after"):
        if b"level:" not in snaps[tag][0] or b"IsStatusOverride" not in snaps[tag][1]:
            raise Fail("battery/thermal snapshot looks empty")
    m = re.search(rb"Displayed com\.android\.settings/\.Settings[^\n]*?: \+(?:(\d+)s)?(\d+)ms", collected)
    disp = (int(m.group(1) or 0) * 1000 + int(m.group(2))) if m else None
    # app-bound = the keyevent (blocked by the launching app) + the wait for the marker
    app_ns = sum(s["ns"] for s in r.steps if s["name"] in ("input keyevent", "wait for marker (app-bound)"))
    r.facts["displayed_ms"] = disp
    r.facts["polls"] = r.facts.get("marker_polls")
    r.facts["app_bound_ms"] = app_ns / 1e6
    r.facts["overhead_ms"] = (sum(s["ns"] for s in r.steps) - app_ns) / 1e6
    return r


# ----------------------------------------------------------------------------- driver
def host_ok():
    if subprocess.run(["pgrep", "-x", "rustc"], capture_output=True).stdout.strip():
        return False, "rustc running"
    load1 = float(os.getloadavg()[0])
    return load1 < 4.0, f"load1 {load1:.2f}"


def wait_host(limit_s=int(os.environ.get("AGENT_LOOP_WAIT_S", "1200"))):
    t = time.time()
    while True:
        ok, why = host_ok()
        if ok:
            return why
        if time.time() - t > limit_s:
            raise SystemExit(f"host busy ({why}): refusing to time")
        time.sleep(5)


def make_backend(v):
    if v == "stock":
        return Cli(STOCK_PATH, "stock")
    if v == "cli":
        return Cli(ADB2, "cli")
    return Serve(v)


def main():
    global STOCK_PATH
    if PORT in ("", "5037") or not SERIAL:
        sys.exit("refusing to run: need ANDROID_ADB_SERVER_PORT (not 5037) and ADB_BENCH_SERIAL")
    STOCK_PATH = subprocess.run(["bash", "-c", f"command -v {STOCK}"], capture_output=True, text=True).stdout.strip()
    _, outdir, flow, repeats, variants = sys.argv[1:6]
    verify_only = "--verify-only" in sys.argv
    repeats = int(repeats)
    variants = variants.split(",")
    os.makedirs(outdir, exist_ok=True)
    tmp = tempfile.mkdtemp(prefix="agent-loop-")
    cfg_path = os.path.join(tmp, "config.json")
    open(cfg_path, "wb").write(CONFIG_BYTES)
    stock = Cli(STOCK_PATH, "stock")
    ctx = {"tmp": tmp, "cfg_path": cfg_path}
    fn = settings_flow if flow == "settings" else trial_flow
    # reference values from stock (info), and the display size
    out = stock.sh("wm size")[0].decode()
    ctx["size"] = tuple(int(x) for x in re.search(r"(\d+)x(\d+)", out).groups())
    setup(stock, "settings", ctx)  # records ctx["home"] for both flows
    if flow == "settings":
        ctx["ref_info"] = _stable(_parse_info(stock, stock.many(_info_reqs(stock))))
    warm = None
    if "warm" in variants:
        warm = Serve("warm")
        warm.start()
        warm.devices()
        warm.x(["true"])  # opens (and, if needed, deploys) the agent before timing
    log = open(os.path.join(outdir, f"runs-{flow}.jsonl"), "a")
    order = list(variants)
    total_rounds = repeats + (0 if verify_only else 1)  # round 0 is an untimed-for-stats warm-up
    for rnd in range(total_rounds):
        rot = order[rnd % len(order):] + order[:rnd % len(order)]  # rotate: no variant always first
        for v in rot:
            load = wait_host()
            setup(stock, flow, ctx)
            b = warm if v == "warm" else make_backend(v)
            rec = {"flow": flow, "variant": v, "round": rnd - (0 if verify_only else 1), "load": load}
            t = now()
            try:
                if v == "warm":
                    b.procs = 0
                    b.routes = []
                run = fn(b, ctx)
                rec.update(ok=True, total_ns=sum(s["ns"] for s in run.steps),
                           steps=run.steps, facts=run.facts,
                           procs=sum(s["procs"] for s in run.steps))
            except Exception as e:  # a failed verification invalidates the run, loudly
                rec.update(ok=False, error=f"{type(e).__name__}: {e}")
            finally:
                if v != "warm":
                    b.close()
            rec["wall_ns"] = now() - t
            if verify_only or rnd > 0:
                log.write(json.dumps(rec) + "\n")
                log.flush()
            print(f"{flow} r{rnd} {v:6s} {'ok ' if rec['ok'] else 'FAIL'} "
                  f"{rec.get('total_ns', 0) / 1e6:8.1f} ms procs={rec.get('procs')} {rec.get('error', '')}",
                  flush=True)
            if not rec["ok"] and verify_only:
                raise SystemExit(f"verification failed for {v}: {rec['error']}")
    if warm:
        warm.close()
    stock.sh(f"am force-stop {SETTINGS}; input keyevent KEYCODE_HOME; rm -rf {DEVDIR}")


STOCK_PATH = ""
if __name__ == "__main__":
    main()
