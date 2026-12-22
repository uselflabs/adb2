#!/usr/bin/env python3
"""Audit of #169, AGREE condition 1: is a COLD `ui dump` slower with the new helper jar (native
libraries inside) than with origin/main's? Tries to falsify "it does not regress".

  python3 -I bench/probes/ui-helper/jarcost_audit.py --old target/jarcost/adb2-old --new target/jarcost/adb2-new \
      [--emulator emulator-5560 --emulator-port 5130] [--phone-model SM-A045F --phone-lease-granted] \
      [--present 24] [--missing 24]

OLD and NEW are release binaries of one CLI source that differ only in the embedded jar; the run
refuses to start unless each holds exactly the jar it is named for. Devices run one after the other.
The phone is found by its model on server 5146, so its serial is in no command and no file. No adb
server is started or stopped: a missing one is an error.

One round is one case (jar present, or missing) on one device: old and new back to back, the order
alternating within the case. Before each timed call, untimed: `ui release`, wait until no helper
process is left, set and check the jar's state, settle 1 s. The timed call is a fresh
`adb2 --json --via agent ui dump`. It counts only with `helper: started` and one dump request, and
only if this binary's jar is on the device afterwards. A round is kept or dropped whole.
"present" is a page-cache-warm jar on both arms: dropping the cache needs root.

RULES, fixed before any data was taken
  threshold  20 ms. It is about 1.6% of a cold dump on the emulator (1.24 s) and 0.8% on the A04
             (2.5 s), and less than one 50 ms poll step of the start script, which quantises
             each sample; a user cannot notice less, and more is a real cost per start. The same
             step means that a device cost under 50 ms reaches the wall time only as an average over
             many calls: device-hash.txt holds the unquantised hash times.
  estimate   Hodges-Lehmann of the paired differences new - old, with the 90% signed-rank interval
             [lo, hi] (5% on each side). No sample is removed as an outlier. The plain median of the
             differences, their quartiles and both arms' medians are printed next to it.
  verdict    REGRESSES      lo > 0 and estimate >= 20
             NO REGRESSION  hi < 20 (a slowdown below the threshold is still stated when lo > 0)
             INCONCLUSIVE   anything else. Not a pass.
  metric     `total`, the wall time of the call. If it is INCONCLUSIVE, `start` decides (spawn to the
             dump request being sent: the part in which the jar is hashed, pushed and loaded),
             provided the interval of `tail` (the rest: UiAutomation connect, idle wait, dump) holds 0.
  invalid    stock drift over 15% (max/min - 1 of the block medians), an arm with sd > 25% of its
             mean, more than 10% of the rounds lost to a failed arm, or too few rounds.
  merge      As agreed with worker-3 on #169 before any timed data: "present" decides, on every
             device, with the 20 ms rule. "missing" is a one-time cost per jar version and device: it
             is judged by the same three-way rule with 100 ms in place of 20, and its 20 ms reading
             is printed as information. INCONCLUSIVE is not a pass in either.
  prior      The A04 with the jar missing is the case most likely to fail: 856,804 more bytes at the
             33 MB/s of a 100 MiB push (PLAN 1.1) are 26 ms [E] before any hashing.
Load: a round with load1 >= 8 or a running rustc at its start or end is discarded and counted. The
run waits for a quiet host for at most 45 minutes in all, then gives up (exit 3).
"""
import argparse, atexit, hashlib, json, os, re, shutil, signal, socket, statistics, subprocess, sys, tempfile, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".."))
OLD_JAR = "7bebe315e16394f2545a8f1f8fa1c6d73edbee131bc860d2017cdb89321b34fe"  # origin/main 0e99b2d
NEW_JAR = "e4605f20c2f3b84600785f7829c1e528c819d3e7f41f794c81d4c91e28185891"  # 43f75b0
THRESHOLD_MS, MAX_LOAD, MAX_DRIFT = 20.0, 8.0, 0.15
LIMIT = {"present": THRESHOLD_MS, "missing": 100.0}
Z90 = 1.6449  # 5% on each side

p = argparse.ArgumentParser()
p.add_argument("--old", required=True)
p.add_argument("--new", required=True)
p.add_argument("--old-jar", default=os.path.join(ROOT, "target/jarcost/old.jar"))
p.add_argument("--new-jar", default=os.path.join(ROOT, "target/jarcost/new.jar"))
p.add_argument("--emulator")
p.add_argument("--emulator-port", type=int, default=5130)
p.add_argument("--phone-model")
p.add_argument("--phone-lease-granted", action="store_true")
p.add_argument("--present", type=int, default=24)
p.add_argument("--missing", type=int, default=24)
p.add_argument("--stock-blocks", type=int, default=4)
p.add_argument("--max-wait", type=float, default=45 * 60)
p.add_argument("--settle", type=float, default=1.0)
p.add_argument("--adb", default="adb")
p.add_argument("--dry", metavar="OUTDIR", help="fake adb and adb2, no server check, results to OUTDIR")
p.add_argument("--dry-load", help="with --dry: a file whose lines are successive load1 readings (the last repeats)")
o = p.parse_args()
if o.dry and o.adb == "adb":
    sys.exit("--dry needs a fake --adb")
if o.dry_load and not o.dry:
    sys.exit("--dry-load needs --dry")
if o.phone_model and not (o.phone_lease_granted or o.dry):
    sys.exit("the phone needs its lease: pass --phone-lease-granted only when the lease was granted to you")
if not (o.emulator or o.phone_model):
    sys.exit("name --emulator and/or --phone-model")
if o.emulator and not (o.emulator.startswith("emulator-") and 5130 <= o.emulator_port <= 5145):
    sys.exit("--emulator takes emulator-<console>, --emulator-port 5130-5145")

OUT = o.dry or os.path.join(ROOT, "bench/results/ui-jarcost", time.strftime("%Y%m%d-%H%M%S"))
os.makedirs(OUT, exist_ok=bool(o.dry))
state = tempfile.mkdtemp(prefix="adb2-jarcost-")
secrets = set()  # serials to keep out of every file
runlog = open(os.path.join(OUT, "run.log"), "w")
waited = 0.0
loads = [float(x) for x in open(o.dry_load)] if o.dry_load else None


def redact(s):
    for x in secrets:
        s = s.replace(x, "<serial>")
    return s.replace(os.path.expanduser("~"), "~").replace(os.path.basename(os.path.expanduser("~")), "<user>")


def say(*a):
    s = redact(" ".join(str(x) for x in a))
    print(s, flush=True)
    runlog.write(s + "\n")
    runlog.flush()


def give_up(code, why):
    say(f"GAVE UP: {why}")
    sys.exit(code)


def stopped(n, _):
    for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, signal.SIG_IGN)
    sys.exit(128 + n)


for s_ in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
    signal.signal(s_, stopped)


def load1():
    if loads:
        return loads.pop(0) if len(loads) > 1 else loads[0]
    return os.getloadavg()[0]


def busy(l):
    if l >= MAX_LOAD:
        return f"load1 {l:.1f}"
    if not o.dry and subprocess.run(["pgrep", "-x", "rustc"], capture_output=True).returncode == 0:
        return "rustc is running"
    return None


def wait_quiet():
    """load1 once the host is quiet. The 45 minutes are one budget for the whole run."""
    global waited
    told = False
    while True:
        l = load1()
        why = busy(l)
        if not why:
            return l
        if waited >= o.max_wait:
            give_up(3, f"the host was not quiet ({why}) within {o.max_wait / 60:.0f} minutes of waiting; "
                       "the rounds already in rounds.tsv are not a result")
        if not told:
            say(f"waiting for a quiet host: {why}")
            told = True
        step = min(10.0, o.max_wait) if not o.dry else 0.05
        time.sleep(step)
        waited += step


def base_env(port):
    e = {k: v for k, v in os.environ.items()
         if not k.startswith("ADB2_") and k not in ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS", "ANDROID_SERIAL")}
    e.update(ANDROID_ADB_SERVER_PORT=str(port), ADB_USB="0")
    return e


def server_up(port):
    if o.dry:
        return
    try:
        socket.create_connection(("127.0.0.1", port), 2).close()
    except OSError:
        give_up(4, f"no adb server on {port}, and it is not ours to start")


class Void(Exception):
    """The round does not count. `arm`: the timed call itself failed (not the host or the screen)."""

    def __init__(self, why, arm=False):
        super().__init__(why)
        self.arm = arm


def hodges_lehmann(d):
    """(estimate, lo, hi): median of the Walsh averages and the signed-rank interval."""
    n = len(d)
    w = sorted((d[i] + d[j]) / 2 for i in range(n) for j in range(i, n))
    k = int(n * (n + 1) / 4 - Z90 * (n * (n + 1) * (2 * n + 1) / 24) ** 0.5)
    k = max(k - 1, 0)  # the k-th smallest, counted from 1
    return statistics.median(w), w[k], w[len(w) - 1 - k]


def judge(est, lo, hi, limit=THRESHOLD_MS):
    if lo > 0 and est >= limit:
        return "REGRESSES"
    if hi < limit:
        return "NO REGRESSION"
    return "INCONCLUSIVE"


class Device:
    def __init__(self, tag, serial, port, transport):
        self.tag, self.serial, self.port, self.transport = tag, serial, port, transport
        self.env = dict(base_env(port), ADB2_STATE_DIR=os.path.join(state, tag))
        os.makedirs(self.env["ADB2_STATE_DIR"], mode=0o700)
        self.out = os.path.join(OUT, tag)
        os.makedirs(self.out, exist_ok=bool(o.dry))
        self.rows, self.stock, self.voids = [], [], []

    def adb(self, *a, timeout=60):
        return subprocess.run([o.adb, "-s", self.serial, *a], capture_output=True, env=self.env,
                              stdin=subprocess.DEVNULL, timeout=timeout)

    def sh(self, cmd):
        return self.adb("shell", cmd).stdout.decode(errors="replace").replace("\r", "").strip()

    def a2(self, arm, *a, env=None):
        e = dict(self.env, **(env or {}))
        t0, t = time.time_ns(), time.perf_counter()
        r = subprocess.run([BIN[arm], "-s", self.serial, *a], capture_output=True, env=e,
                           stdin=subprocess.DEVNULL, timeout=60)
        return r, (time.perf_counter() - t) * 1000, t0

    def dir(self):
        with open(os.path.join(self.env["ADB2_STATE_DIR"], "secret"), "rb") as f:
            d = "/data/local/tmp/adb2-ui-" + hashlib.sha256(f.read()).hexdigest()[:8]
        assert re.fullmatch(r"/data/local/tmp/adb2-ui-[0-9a-f]{8}", d)
        return d

    def helpers(self):
        return self.sh("grep -l '[d]ev.adb2.ui.UiHelper' /proc/[0-9]*/cmdline 2>/dev/null | wc -l")

    def no_helper(self):
        """Release ours, then wait until no helper process of anybody is left: cold means cold."""
        self.a2("new", "ui", "release")
        for _ in range(50):
            n = self.helpers()
            if n == "0":
                return
            time.sleep(0.1)
        raise Void(f"a UI helper is still running after release ({n!r})")

    def screen(self, wake):
        if wake:
            self.sh("input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard")
            time.sleep(o.settle)
        s = self.sh("dumpsys power | grep -m1 mWakefulness=; dumpsys activity activities | grep -i keyguardshowing; "
                    "dumpsys window | grep -E 'mDreamingLockscreen|isKeyguardShowing'")
        if "mWakefulness=Awake" not in s:
            raise Void("the screen is not awake")
        if re.search(r"(KeyguardShowing|mDreamingLockscreen)=true", s, re.I):
            raise Void("a keyguard is showing")
        if not re.search(r"KeyguardShowing=false", s, re.I):
            raise Void("keyguard state unknown")

    def jars(self):
        return set(re.findall(r"adb2-ui-[0-9a-f]{12}\.jar", self.sh(f"ls {self.dir()}")))

    def cold(self, arm, case):
        mine = f"adb2-ui-{SHA[arm][:12]}.jar"
        self.no_helper()
        if case == "missing":
            # and what ART may have compiled from it; the other arm's files stay
            self.sh(f"rm -f {self.dir()}/{mine} {self.dir()}/oat/*/{mine[:-4]}.*")
        have = self.jars()
        if (mine in have) != (case == "present"):
            raise Void(f"the {arm} jar is {'there' if mine in have else 'not there'} before a '{case}' call")
        time.sleep(o.settle)
        marks = os.path.join(state, "marks")
        if os.path.exists(marks):
            os.unlink(marks)
        r, total, t0 = self.a2(arm, "--json", "--via", "agent", "ui", "dump", env={"ADB2_PHASE_LOG": marks})
        try:
            v = json.loads(r.stdout)
        except ValueError:
            v = {}
        if r.returncode != 0 or v.get("ok") is not True or v.get("helper") != "started" or v.get("via") != "agent":
            raise Void(f"{arm} {case}: rc={r.returncode} ok={v.get('ok')} via={v.get('via')} helper={v.get('helper')} "
                       + r.stderr.decode(errors="replace").strip()[:160], arm=True)
        xml = v.get("xml") or ""
        if "</hierarchy>" not in xml:
            raise Void(f"{arm} {case}: the reply holds no complete dump", arm=True)
        sent = [int(l.split()[1]) for l in open(marks) if l.startswith("req_sent ")]
        if len(sent) != 1:
            raise Void(f"{arm} {case}: {len(sent)} dump requests in one call", arm=True)
        start = (sent[0] - t0) / 1e6
        # not part of the verdict: the CLI hashes its embedded jar on every call, warm ones too
        w, warm, _ = self.a2(arm, "--json", "--via", "agent", "ui", "dump")
        if b'"helper":"warm"' not in w.stdout:
            warm = float("nan")
        if mine not in self.jars():
            raise Void(f"{arm} {case}: its jar is not on the device after the call", arm=True)
        return dict(total=total, start=start, tail=total - start, warm=warm, bytes=len(xml))

    def stock_block(self, name):
        self.screen(wake=True)
        self.no_helper()
        ts = []
        for _ in range(3):
            t = time.perf_counter()
            r = self.adb("exec-out", "uiautomator dump /dev/tty")
            ms = (time.perf_counter() - t) * 1000
            if b"</hierarchy>" not in r.stdout:
                raise Void("the stock control returned no dump")
            ts.append(ms)
        return ts

    def verify(self):
        """Untimed: both arms print stock's bytes. The dumps stay in memory: they are screen text."""
        f = f"/data/local/tmp/adb2-jarcost-{os.getpid()}.xml"

        def stock():
            self.no_helper()
            self.sh(f"uiautomator dump {f} >/dev/null 2>&1")
            b = self.adb("exec-out", f"cat {f}").stdout
            self.sh(f"rm -f {f}")
            return b

        for left in (2, 1, 0):
            try:
                self.screen(wake=True)
            except Void:
                if not left:
                    raise
                continue
            a = stock()
            got = {}
            for arm in ("old", "new"):
                self.no_helper()
                got[arm] = self.a2(arm, "--via", "agent", "ui", "dump")[0].stdout
            b = stock()
            if b"</hierarchy>" in a and all(g in (a, b) for g in got.values()):
                return f"both arms print stock's bytes ({len(a)} bytes, bracketed by two stock dumps)"
        give_up(5, f"{self.tag}: in 3 tries an arm's dump differed from the stock dumps around it "
                   f"(bytes: stock {len(a)}/{len(b)}, old {len(got['old'])}, new {len(got['new'])})")

    def write_env(self):
        g = lambda k: self.sh(f"getprop {k}")
        up = float(self.sh("cat /proc/uptime").split()[0])
        if up < 300 and not o.dry:
            give_up(5, f"{self.tag}: booted {up:.0f} s ago; settle for 5 minutes first")
        git = lambda *a: subprocess.run(["git", "-C", ROOT, *a], capture_output=True).stdout.decode().strip()
        lines = [f"date: {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())}", f"dry-run: {bool(o.dry)}",
                 f"transport: {self.transport}", f"port: {self.port}", f"model: {g('ro.product.model')}",
                 f"android: {g('ro.build.version.release')}", f"boot_id: {self.sh('cat /proc/sys/kernel/random/boot_id')}",
                 f"uptime-s: {up:.0f}", f"git: {git('rev-parse', 'HEAD')}",
                 f"runner-sha256: {sha_file(os.path.abspath(__file__))}",
                 f"stock-sha256: {sha_file(shutil.which(o.adb) or o.adb)}",
                 *(f"{a}: binary {sha_file(BIN[a])} ({os.path.getsize(BIN[a])} bytes), jar {SHA[a]}" for a in ("old", "new")),
                 f"rounds wanted: present {o.present}, missing {o.missing}; settle {o.settle} s",
                 f"loadavg: {os.getloadavg()}", f"battery: {' '.join(self.sh('dumpsys battery | grep -E temperature').split())}"]
        with open(os.path.join(self.out, "env.txt"), "w") as f:
            f.write(redact("\n".join(lines)) + "\n")

    def hash_cost(self):
        """Attribution only: ten device-side hashes of each jar (the start script does one, the helper another)."""
        s = ""
        for arm in ("old", "new"):
            j = f"{self.dir()}/adb2-ui-{SHA[arm][:12]}.jar"
            s += f"{arm}: 10 x sha256sum\n" + self.sh("{ time (for i in 1 2 3 4 5 6 7 8 9 10; do sha256sum < " + j + " >/dev/null; done); } 2>&1") + "\n"
        with open(os.path.join(self.out, "device-hash.txt"), "w") as f:
            f.write(redact(s))

    def wait_foreign(self):
        """A helper left by the device's previous user ends by its own TTL (300 s): never killed here."""
        end = time.time() + 310
        while self.helpers() != "0":
            if time.time() > end:
                raise Void("somebody's UI helper is still running after 310 s")
            time.sleep(5)

    def run(self):
        server_up(self.port)
        wait_quiet()
        self.wait_foreign()
        self.write_env()
        say(f"== {self.tag} ({self.transport}): {self.verify()}")
        # the cases spread evenly over the session
        n = o.present + o.missing
        plan = sorted([((i + 0.5) / o.present, "present") for i in range(o.present)]
                      + [((i + 0.5) / o.missing, "missing") for i in range(o.missing)])
        todo = [c for _, c in plan]
        blocks = {round(i * n / (o.stock_blocks - 1)) for i in range(o.stock_blocks)}
        done, lost, discards, turn = 0, 0, 0, {"present": 0, "missing": 0}
        tsv = open(os.path.join(self.out, "rounds.tsv"), "w")
        tsv.write("case\tround\tfirst\tload1_start\tload1_end\t" + "\t".join(
            f"{a}_{m}" for a in ("old", "new") for m in ("total", "start", "tail", "warm", "bytes")) + "\n")
        while todo or done in blocks:
            stock_turn = done in blocks
            case = None if stock_turn else todo[0]
            first = "old" if stock_turn or turn[case] % 2 == 0 else "new"
            l0 = wait_quiet()
            server_up(self.port)
            try:
                if stock_turn:
                    ts = self.stock_block(done)
                else:
                    self.screen(wake=True)
                    r = {a: self.cold(a, case) for a in ((first, "new" if first == "old" else "old"))}
                    self.screen(wake=False)
                l1 = load1()
                if busy(l1):
                    raise Void(f"load: {busy(l1)} at the end of the round")
            except (Void, subprocess.TimeoutExpired) as e:
                why = redact(str(e) if isinstance(e, Void) else "a command took over 60 s")
                self.voids.append((case or "stock", why, getattr(e, "arm", True)))
                say(f"   dropped {case or 'stock'} round: {why}")
                by_load = why.startswith("load")
                lost += not by_load
                discards += by_load
                if lost > max(6, n // 4) or discards > n:
                    say(f"   {lost} rounds dropped, {discards} discarded for load: stopping {self.tag} early")
                    break
                continue
            if stock_turn:
                blocks.discard(done)
                self.stock.append(ts)
                say(f"   stock control after {done} rounds: {' '.join(f'{t:.0f}' for t in ts)} ms, load1 {l0:.1f}/{l1:.1f}")
                continue
            todo.pop(0)
            done += 1
            self.rows.append((case, r["old"], r["new"]))
            tsv.write(f"{case}\t{turn[case]}\t{first}\t{l0:.2f}\t{l1:.2f}\t" + "\t".join(
                f"{r[a][m]:.2f}" for a in ("old", "new") for m in ("total", "start", "tail", "warm", "bytes")) + "\n")
            tsv.flush()
            say(f"   {done}/{n} {case} {first} first: old {r['old']['total']:.0f} new {r['new']['total']:.0f} "
                f"diff {r['new']['total'] - r['old']['total']:+.0f} (start {r['new']['start'] - r['old']['start']:+.0f}) ms, load1 {l0:.1f}/{l1:.1f}")
            turn[case] += 1
        tsv.close()
        if self.rows:
            self.hash_cost()

    def report(self):
        L, verdicts = [f"## {self.tag} ({self.transport})", ""], {}
        med = [statistics.median(b) for b in self.stock]
        drift = max(med) / min(med) - 1 if len(med) > 1 else None
        bad = []
        if drift is None or len(med) < o.stock_blocks:
            bad.append("stock control incomplete")
        elif drift > MAX_DRIFT:
            bad.append(f"stock drift {drift:.1%}")
        arm_lost = sum(1 for v in self.voids if v[2])
        if arm_lost > 0.1 * max(1, len(self.rows)):
            bad.append(f"{arm_lost} rounds lost to a failed arm")
        all_stock = [t for b in self.stock for t in b]
        if med:
            L += [f"Stock control (`exec-out uiautomator dump /dev/tty`): block medians {', '.join(f'{m:.0f}' for m in med)} ms, "
                  f"drift {'n/a' if drift is None else f'{drift:.1%}'} (limit 15%), overall median {statistics.median(all_stock):.1f} ms.", ""]
        by_load = sum(1 for v in self.voids if v[1].startswith("load"))
        L += [f"Rounds kept {len(self.rows)}, discarded for load {by_load}, dropped otherwise {len(self.voids) - by_load}.", ""]
        L += [f"- {c}: {w}" for c, w, _ in self.voids] + ([""] if self.voids else [])
        L += ["| case | metric | n | old median ms | new median ms | HL new-old ms | 90% interval | median diff | quartiles of diff | sd of diff | says |",
              "|---|---|---:|---:|---:|---:|---|---:|---|---:|---|"]
        for case, want in (("present", o.present), ("missing", o.missing)):
            rows = [(a, b) for c, a, b in self.rows if c == case]
            if len(rows) < max(5, 0.8 * want):
                verdicts[case] = f"INVALID ({len(rows)} of {want} rounds)"
                continue
            res, noise = {}, []
            for m in ("total", "start", "tail", "warm"):
                pr = [(a[m], b[m]) for a, b in rows if a[m] == a[m] and b[m] == b[m]]
                if len(pr) < 5:
                    continue
                d = [b - a for a, b in pr]
                est, lo, hi = res[m] = hodges_lehmann(d)
                q = statistics.quantiles(d, n=4)
                if m == "total":
                    noise = [n for n, x in zip(("old", "new"), zip(*pr)) if statistics.stdev(x) > 0.25 * statistics.mean(x)]
                L.append(f"| {case} | {m} | {len(d)} | {statistics.median(a for a, _ in pr):.1f} | {statistics.median(b for _, b in pr):.1f} "
                         f"| {est:+.1f} | [{lo:+.1f}, {hi:+.1f}] | {statistics.median(d):+.1f} | {q[0]:+.1f} .. {q[2]:+.1f} "
                         f"| {statistics.stdev(d):.1f} | {judge(est, lo, hi) if m in ('total', 'start') else 'not judged'} |")

            def rule(limit):
                by, v = "total", judge(*res["total"], limit)
                if v == "INCONCLUSIVE" and res["tail"][1] <= 0 <= res["tail"][2]:
                    by, v = "start", judge(*res["start"], limit)
                est, lo, hi = res[by]
                t = f"{v} at {limit:.0f} ms (by {by}: {est:+.1f} ms, 90% [{lo:+.1f}, {hi:+.1f}])"
                return t + (", measurably slower but below the threshold" if v == "NO REGRESSION" and lo > 0 else "")

            text = rule(LIMIT[case])
            if case == "missing":
                text += f"; for information {rule(THRESHOLD_MS)}"
            why = bad + [f"sd over 25% of the mean ({a})" for a in noise]
            verdicts[case] = f"INVALID ({'; '.join(why)}); would read {text}" if why else text
        L += [""] + [f"**{self.tag}, jar {c}: {v}**" for c, v in verdicts.items()] + [""]
        return L, verdicts

    def cleanup(self):
        try:
            d = self.dir()
        except OSError:
            return
        self.a2("new", "ui", "release")
        self.sh(f"rm -rf {d}")


def sha_file(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


BIN = {"old": os.path.abspath(o.old), "new": os.path.abspath(o.new)}
SHA = {"old": sha_file(o.old_jar), "new": sha_file(o.new_jar)}
if not o.dry and (SHA["old"], SHA["new"]) != (OLD_JAR, NEW_JAR):
    sys.exit("the jar files are not origin/main's and 43f75b0's")
jar_bytes = {a: open(p_, "rb").read() for a, p_ in (("old", o.old_jar), ("new", o.new_jar))}
for a in BIN:
    b = open(BIN[a], "rb").read()
    if [b.count(jar_bytes["old"]), b.count(jar_bytes["new"])] != ([1, 0] if a == "old" else [0, 1]):
        sys.exit(f"the {a} binary does not hold exactly the {a} jar")

devices = []


def cleanup():
    for d in devices:
        try:
            d.cleanup()
        except Exception as e:  # the other device still gets its cleanup
            say(f"cleanup of {d.tag} failed: {type(e).__name__}")
    shutil.rmtree(state, True)


def privacy():
    """Nothing personal may be in the results: runs on every way out, after the cleanup."""
    runlog.flush()
    home = os.path.expanduser("~")
    needles = [x.encode() for x in (*secrets, home, os.path.basename(home))]
    leaks = [n for dp, _, names in os.walk(OUT) for n in names
             if any(x in open(os.path.join(dp, n), "rb").read() for x in needles)]
    say("privacy check: " + ("FAILED in " + ", ".join(leaks) if leaks
                             else "no phone serial, home path or user name in the results"))


atexit.register(privacy)
atexit.register(cleanup)
if o.emulator:
    devices.append(Device("emulator", o.emulator, o.emulator_port, "emulator TCP"))
if o.phone_model:
    server_up(5146)
    r = subprocess.run([o.adb, "devices", "-l"], capture_output=True, env=base_env(5146), timeout=20).stdout.decode()
    m = [l.split()[0] for l in r.splitlines()
         if re.search(r"\sdevice\s", l) and f"model:{o.phone_model.replace('-', '_')}" in l.split()]
    if len(m) != 1:
        sys.exit(f"{len(m)} ready devices of model {o.phone_model} on 5146, need exactly 1")
    secrets.add(m[0])
    devices.append(Device("phone", m[0], 5146, "USB 2.0"))

say(f"jarcost audit{' (DRY RUN, fake devices)' if o.dry else ''}: old jar {SHA['old'][:12]}, new jar {SHA['new'][:12]}, "
    f"limits: present 20 ms (decides), missing 100 ms, {o.present} present + {o.missing} missing rounds per device")
summary = [f"# Cold `ui dump`, old jar against new jar (#169){' -- DRY RUN, FAKE DATA' if o.dry else ''}", "",
           "Rules, threshold and metrics: the header of `bench/probes/ui-helper/jarcost_audit.py`, written before the data.",
           "Rule agreed on #169 before any timed data: jar present decides at 20 ms on every device; jar missing blocks at 100 ms.", ""]
allv = []
for d in devices:
    t = time.time()
    try:
        d.run()
        L, v = d.report()
    except (Void, subprocess.TimeoutExpired, OSError, ValueError, IndexError, UnboundLocalError) as e:
        # never a traceback: it would print the command line, which holds the serial
        why = str(e) if isinstance(e, Void) else type(e).__name__
        L, v = [f"## {d.tag}", "", f"**{d.tag}: INVALID, the run stopped: {why}**", ""], {"all": "INVALID"}
        say(f"== {d.tag} stopped: {why}")
    summary += L
    allv += v.values()
    # a give-up on the next device must not lose this one
    with open(os.path.join(OUT, "SUMMARY.md"), "w") as f:
        f.write(redact("\n".join(summary)) + "\n")
    say(f"== {d.tag} took {time.time() - t:.0f} s")
if all(v.startswith("NO REGRESSION") for v in allv):
    final = "CONFIRMED on the devices run: every cell is below its limit (present 20 ms, missing 100 ms)"
elif any(v.startswith("REGRESSES") for v in allv):
    final = "NOT REPRODUCED: at least one cell reaches its limit"
else:
    final = "NOT SHOWN: a cell is inconclusive or invalid"
summary += [f"**Claim \"cold `ui dump` does not regress\": {final}**"]
with open(os.path.join(OUT, "SUMMARY.md"), "w") as f:
    f.write(redact("\n".join(summary)) + "\n")
print(redact("\n".join(summary)))
say("results:", os.path.relpath(OUT, ROOT) if not o.dry else "(dry)")
