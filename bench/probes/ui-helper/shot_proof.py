#!/usr/bin/env python3
"""Device proofs of the helper's capture op (#169, phase 1). Notes, not a benchmark claim.

  export ANDROID_ADB_SERVER_PORT=51xx ADB_USB=0     (jarcost on a USB phone: port 5146, ADB_USB unset)
  python3 -I bench/probes/ui-helper/shot_proof.py invariants SERIAL JAR OUTDIR
  python3 -I bench/probes/ui-helper/shot_proof.py matrix     SERIAL JAR OUTDIR [REPS]
  python3 -I bench/probes/ui-helper/shot_proof.py faults     SERIAL JAR OUTDIR
  python3 -I bench/probes/ui-helper/shot_proof.py smoke      SERIAL JAR OUTDIR
  python3 -I bench/probes/ui-helper/shot_proof.py jarcost    SERIAL ADB2_OLD ADB2_NEW OUTDIR [ROUNDS]

JAR is crates/adb2-cli/assets/adb2-ui.jar, with libadb2shot-<abi>.so beside it. The jar holds no
library: the scripts push the one a `no_library` answer asks for, as the host will. invariants and matrix start the helper themselves (the
command line of adb2_core::agent::ui_helper, with short TTLs) and speak to it through client.py.
matrix needs the pixcmp of bench/probes/screen-ui/rawenc (cargo build --release there). It wakes the
screen and rotates the display, and puts both rotation settings back on any exit; a round counts only
with the expected window in front and no keyguard (front.sh). smoke takes two shots and reports the
token route and which library file was mapped. Neither saves a frame.
On a USB phone (server 5146, which this script never starts or stops) only smoke, matrix and jarcost
run. smoke and matrix also need SHOT_PHONE_LEASE=1 and ADB_USB=0: the holder of the phone's lease
sets SHOT_PHONE_LEASE, nobody else.
faults builds a proof-only jar from the sources (JDK 17, build-tools and platform as build.sh) with
the libraries beside JAR, in which flag files on the device make a capture fail in ways a device does not
produce on demand: a refused dataspace, a capture longer than the helper's limit, a failing token
probe, a reply over the frame limit, a 15 MB reply for clients that stop reading.
jarcost times a cold `ui dump` with the old and the new jar, rotating their order, with the jar on
the device and with it removed. The jar is embedded in adb2, so it takes two binaries: build
ADB2_NEW, then put origin/main's jar in place (git show origin/main:crates/adb2-cli/assets/adb2-ui.jar),
build ADB2_OLD with another CARGO_TARGET_DIR, and `git checkout` the asset back.
The serial and the home directory are replaced in everything printed and saved.
"""
import atexit, hashlib, hmac, json, os, shutil, signal, socket, statistics, struct, subprocess, sys, tempfile, threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from client import Conn, readn  # noqa: E402

PNG = b"\x89PNG\r\n\x1a\n"
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
port_env = os.environ.get("ANDROID_ADB_SERVER_PORT", "")
if not (port_env.isdigit() and 5130 <= int(port_env) <= 5199):
    sys.exit("set ANDROID_ADB_SERVER_PORT to your private port in 5130-5199")
mode, serial = sys.argv[1], sys.argv[2]
# 5146 is the one server that owns the USB phones. invariants rotates through helpers and animations
# and faults injects failures: neither runs there.
PHONE = port_env == "5146"
if PHONE:
    if mode not in ("jarcost", "smoke", "matrix"):
        sys.exit("server 5146 drives the phones: only smoke, matrix and jarcost run there")
    if mode != "jarcost":
        if os.environ.get("SHOT_PHONE_LEASE") != "1" or os.environ.get("ADB_USB") != "0":
            sys.exit("on the phones: the lease holder sets SHOT_PHONE_LEASE=1, with ADB_USB=0")
        os.environ.pop("KEEP_DIFFERING", None)
    # an adb command would start a server that is not there: it is not ours to start
    try:
        socket.create_connection(("127.0.0.1", 5146), 2).close()
    except OSError:
        sys.exit("no server on 5146")
elif os.environ.get("ADB_USB") != "0":
    sys.exit("set ADB_USB=0: this server must not claim the USB phones")
# an interrupted run still restores and removes what it changed (atexit)
STOP = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


def stopped(n, _):
    for s in STOP:
        signal.signal(s, signal.SIG_IGN)  # a second one must not cut the restore short
    sys.exit(128 + n)


for s in STOP:
    signal.signal(s, stopped)
rest = sys.argv[3:]
outdir = rest[2] if mode == "jarcost" else rest[1]
os.makedirs(outdir, exist_ok=True)
log = open(os.path.join(outdir, mode + ".log"), "w")
tmp = tempfile.mkdtemp(prefix="adb2-shot-proof-")
atexit.register(shutil.rmtree, tmp, True)
A = ["adb", "-s", serial]
failed = []


def redact(s):
    return s.replace(serial, "<serial>").replace(os.path.expanduser("~"), "~")


def say(*a):
    s = redact(" ".join(str(x) for x in a))
    print(s, flush=True)
    log.write(s + "\n")
    log.flush()


def verdict(what, ok, detail=""):
    say(("PASS " if ok else "FAIL ") + what, detail)
    if not ok:
        failed.append(what)


def adb(*args, **kw):
    return subprocess.run(A + list(args), capture_output=True, timeout=60, **kw)


def sh(cmd):
    return adb("shell", cmd).stdout.decode(errors="replace").strip()


def stock_dump_rc():
    return sh("uiautomator dump /sdcard/shot_proof.xml >/dev/null 2>&1; echo $?")


def stock_screencap_ok():
    return adb("exec-out", "screencap", "-p").stdout.startswith(PNG)


class Helper:
    """One helper of this run: its own secret, device directory and socket name."""

    def __init__(self, jar, ttl=120, proc_ttl=300):
        self.secret = os.urandom(32)
        self.secret_file = os.path.join(tmp, "secret-" + os.urandom(4).hex())
        with open(self.secret_file, "wb") as f:
            f.write(self.secret)
        self.dir = "/data/local/tmp/adb2-shotproof-" + os.urandom(4).hex()
        self.name = "adb2-ui-" + hmac.new(self.secret, b"adb2-ui-name", hashlib.sha256).hexdigest()[:16]
        sh(f"mkdir -m 700 {self.dir}")
        atexit.register(sh, f"rm -rf {self.dir}")
        adb("exec-in", f"umask 077; cat > {self.dir}/secret", input=self.secret)
        adb("push", jar, f"{self.dir}/h.jar")
        cmd = (f"CLASSPATH={self.dir}/h.jar:/system/framework/uiautomator.jar app_process /system/bin "
               f"dev.adb2.ui.UiHelper --listen {self.dir}/secret --name {self.name} --ttl {ttl} --proc-ttl {proc_ttl}")
        self.proc = subprocess.Popen(A + ["shell", cmd], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                     stderr=open(os.path.join(tmp, "helper-stderr.txt"), "ab"))
        line = self.proc.stdout.readline().decode(errors="replace").strip()
        if not line.startswith("adb2-ui listening "):
            sys.exit("the helper did not start: " + line)
        self.port = int(adb("forward", "tcp:0", f"localabstract:{self.name}").stdout.decode().strip())
        atexit.register(self.stop)

    def conn(self):
        return Conn(self.port, self.secret)

    def put(self, name, data, mode="444"):
        """A file in the helper's directory, written under another name and renamed into place (the
        way adb2 pushes its jar). `adb push` is no use here: adbd copies the user's permission bits to
        group and others (daemon/file_sync_service.cpp:533-535, android-17.0.0_r2), and the helper
        refuses a library they may write."""
        part = f"{self.dir}/{name}.part"
        # shell, not exec-in: it returns only once the command has, with its exit code
        p = adb("shell", "-T", f"head -c {len(data)} > {part} && chmod {mode} {part} && mv -f {part} {self.dir}/{name}",
                input=data)
        if p.returncode != 0:
            sys.exit(f"cannot put {name}: rc {p.returncode} {p.stderr[:200]!r}")

    def install(self, jar):
        """Ask once and push the library the answer names. A helper with the library answers no such
        thing; one without it gets no further than asking (no token lookup, no probe process)."""
        st, p = shot(self.conn())
        if st == 0:
            return self
        if not p.startswith(b"no_library\n"):
            sys.exit("expected no_library: " + describe(st, p))
        abi, sha, name = wanted(p)
        self.put(name, library(jar, abi, sha))
        return self

    def ready(self, jar):
        """A helper that has captured once: library loaded, display token found."""
        self.install(jar)
        st, p = shot(self.conn())
        if st != 0 or not p.startswith(PNG):
            sys.exit("no capture after the push: " + describe(st, p))
        return self

    def pid(self):
        # anchored: the `sh -c` that started the helper holds the same words
        return sh(f"pgrep -f '^app_process .*dev.adb2.ui.UiHelper --listen {self.dir}/'")

    def maps(self):
        return sh(f"cat /proc/{self.pid()}/maps").splitlines()

    def alive(self):
        # the shell that runs the helper ends when the helper does
        return self.proc.poll() is None

    def stop(self):
        try:
            if self.alive():
                self.conn().call(0x21)
                self.proc.wait(10)
        except Exception as e:  # noqa: BLE001 (cleanup: the TTL ends it otherwise)
            say("  cleanup:", e)
        adb("forward", "--remove", f"tcp:{self.port}")
        sh(f"rm -rf {self.dir} /sdcard/shot_proof.xml")
        with open(os.path.join(tmp, "helper-stderr.txt"), errors="replace") as f:
            text = f.read()
        with open(os.path.join(outdir, "helper-stderr.txt"), "w") as f:
            f.write(redact(text))


def shot(c, rid=1):
    st, p = c.call(0x30, rid=rid)
    return st, p


def wanted(p):
    """(abi, sha256, file name) of a `no_library` or `bad_library` answer."""
    words = p.split(b"\n", 1)[-1].decode().split()
    abi, sha = words[0], words[1]
    assert abi in ("arm64-v8a", "x86_64") and len(sha) == 64 and all(c in "0123456789abcdef" for c in sha), p
    return abi, sha, f"libadb2shot-{sha[:12]}.so"


def library(jar, abi, sha):
    """The committed library beside JAR, which must be the one the helper asked for."""
    with open(os.path.join(os.path.dirname(os.path.abspath(jar)), f"libadb2shot-{abi}.so"), "rb") as f:
        data = f.read()
    if hashlib.sha256(data).hexdigest() != sha:
        sys.exit(f"the helper asks for {sha}, not the {abi} library beside the jar")
    return data


def describe(st, p):
    return f"status {st}, {len(p)} B" + ("" if st == 0 else f" {p[:200]!r}")


def invariants(jar):
    say("== 1: capture takes no UiAutomation slot and does not refresh the ui clock")
    h = Helper(jar).ready(jar)
    st, p = shot(h.conn())
    verdict("a shot is a PNG", st == 0 and p.startswith(PNG), describe(st, p))
    verdict("stock uiautomator dump works while the capture service is live", stock_dump_rc() == "0")
    verdict("stock screencap works while the capture service is live", stock_screencap_ok())
    c = h.conn()
    st, p = c.call(0x30, b"\x00")
    verdict("a shot with a payload is bad_request", st == 2, describe(st, p))
    h.stop()

    h = Helper(jar, ttl=4).ready(jar)
    c, u = h.conn(), h.conn()
    st, _ = u.call(0x20, (1000).to_bytes(4, "little"))
    verdict("a dump works", st == 0, str(st))
    end, n = time.time() + 7, 0
    while time.time() < end:
        n += 1
        st, p = shot(c, n)
        time.sleep(0.3)
    rc = stock_dump_rc()
    verdict("shots do not keep the ui slot past its 4 s TTL", rc == "0" and st == 0, f"{n} shots, stock dump rc {rc}")

    h.stop()
    shot_during_dump(jar)

    say("== 2: a release during a capture leaves the process; an idle loop ends at the process TTL")
    h = Helper(jar, ttl=3, proc_ttl=8).ready(jar)  # the library is loaded and the token found
    c, r = h.conn(), h.conn()
    got = {}
    t = threading.Thread(target=lambda: got.__setitem__("shot", shot(c, 2)))
    t.start()
    time.sleep(0.01)
    rst, _ = r.call(0x21)
    t.join(30)
    st, p = got.get("shot", (1, b"no reply"))
    verdict("the shot in flight is answered whole", st == 0 and p.startswith(PNG), describe(st, p))
    time.sleep(1)
    # if the release arrived after the capture had ended, exiting is the correct answer
    say(f"  release status {rst}; helper alive after it: {h.alive()} (True when the release overlapped the capture)")
    if h.alive():
        end = time.time() + 12
        c = h.conn()
        while time.time() < end:
            shot(c)
            time.sleep(0.5)
        verdict("a capture loop keeps the process past its TTL", h.alive())
        time.sleep(11)  # the connection stays open and silent
        verdict("after the loop stops the process exits at its TTL", not h.alive())
    else:
        verdict("release overlapped the capture (rerun if not)", False)
    h.stop()

    library_proofs(jar)


def library_proofs(jar):
    say("== 5: the library is put there when a capture first asks; until then ui works (one helper process)")
    h = Helper(jar)
    c, u = h.conn(), h.conn()
    pid = h.pid()

    def dumps(what):
        st, p = u.call(0x20, (1000).to_bytes(4, "little"))
        verdict(f"a dump works {what}", st == 0 and b"<hierarchy" in p, str(st))

    st, p = shot(c, 1)
    verdict("without the library: no_library", st == 1 and p.startswith(b"no_library\n"), describe(st, p))
    abi, sha, name = wanted(p)
    good = library(jar, abi, sha)
    dumps("without the library")

    def refused(what, rid, reason):
        st, p = shot(c, rid)
        verdict(f"{what}: bad_library", st == 1 and p.startswith(f"bad_library\n{abi} {sha} {reason}".encode()),
                describe(st, p))
        verdict(f"{what}: nothing of it is mapped", not any("libadb2shot" in m for m in h.maps()))

    bad = bytearray(good)
    bad[len(bad) // 2] ^= 1
    h.put(name, bytes(bad))
    refused("one bit flipped", 2, "has another SHA-256")
    h.put(name, good[: len(good) // 2])
    refused("cut in half", 3, "has another SHA-256")
    h.put(name, good, mode="464")
    refused("the right bytes, group-writable", 4, "is writable by group or others")
    h.put("elsewhere.so", good)
    sh(f"ln -sf {h.dir}/elsewhere.so {h.dir}/{name}")
    refused("a link to the right bytes", 5, "cannot be opened")
    # not a fifo: the shell domain may not create one here (mkfifo is denied on the API 37 emulator)
    sh(f"rm -f {h.dir}/{name} && mkdir -m 700 {h.dir}/{name}")
    refused("a directory", 6, "is not a regular file")
    sh(f"rmdir {h.dir}/{name}")
    st, p = shot(c, 7)
    verdict("removed again: no_library", st == 1 and p.startswith(b"no_library\n"), describe(st, p))

    h.put(name, good)
    # the owner checks have no case here: the shell user cannot make a file another uid owns
    sh(f"chmod 770 {h.dir}")
    st, p = shot(c, 8)
    verdict("a group-writable directory: capture_failed",
            st == 1 and p.startswith(b"capture_failed\nthe helper's directory is writable by group or others"),
            describe(st, p))
    verdict("a group-writable directory: nothing of it is mapped", not any("libadb2shot" in m for m in h.maps()))
    sh(f"chmod 700 {h.dir}")
    st, p = shot(c, 9)
    verdict("after the push the next capture works", st == 0 and p.startswith(PNG), describe(st, p))
    mapped = any(f"{h.dir}/{name}" in m and " r-xp " in m for m in h.maps())
    verdict(f"{name} is mapped executable from the helper's directory", mapped)
    verdict("in the same helper process", h.alive() and pid != "" and h.pid() == pid)
    dumps("after the capture")
    h.stop()


def shot_during_dump(jar):
    say("== 1: a shot sent while a dump waits for an animating screen to go idle returns first")
    h = Helper(jar).ready(jar)
    u, c = h.conn(), h.conn()
    w, hgt = (int(v) for v in sh("wm size").split()[-1].split("x"))
    sh("am start -W -a android.settings.SETTINGS >/dev/null")
    # scrolling sends accessibility events with gaps far below the 3 s the dump asks for
    swipes = (f"input swipe {w // 2} {hgt * 7 // 10} {w // 2} {hgt * 3 // 10} 200; "
              f"input swipe {w // 2} {hgt * 3 // 10} {w // 2} {hgt * 7 // 10} 200")
    # bounded by the device's clock: killing the host adb would not surely stop a device loop, and
    # one left swiping would fail the dumps that follow
    loop = f"end=$(($(date +%s)+15)); while [ $(date +%s) -lt $end ]; do {swipes}; done"
    scroller = subprocess.Popen(A + ["shell", loop],
                                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    atexit.register(scroller.kill)
    time.sleep(1)
    got = {}
    t0 = time.time()

    def dump():
        got["dump"] = u.call(0x20, (3000).to_bytes(4, "little"))
        got["dump_s"] = time.time() - t0

    t = threading.Thread(target=dump)
    t.start()
    time.sleep(0.5)  # the dump is inside waitForIdle, holding UiHelper.lock
    st, p = shot(c)
    shot_s = time.time() - t0
    dump_pending = t.is_alive()
    t.join(40)
    scroller.wait(30)  # it ends by itself
    dst, body = got.get("dump", (None, b""))
    verdict("the shot returns while the dump is still waiting", st == 0 and dump_pending,
            f"shot at {shot_s:.2f} s, dump at {got.get('dump_s', -1):.2f} s (status {dst} {body[:40]!r})")
    # a dump that found an idle gap proves nothing about waiting
    verdict("the dump really waited (3 s or more)", got.get("dump_s", 0) >= 3, f"{got.get('dump_s', -1):.2f} s")
    h.stop()


FAULT = "/data/local/tmp/adb2-fault-"


def fault_jar(jar):
    """The sources with the faults injected, built as build.sh builds them, for the libraries beside JAR."""
    repo = REPO
    sdk = os.environ.get("ANDROID_HOME") or os.path.expanduser("~/Library/Android/sdk")
    plat = os.path.join(sdk, "platforms/android-37.0/android.jar")
    work = os.path.join(tmp, "fault")
    shutil.copytree(os.path.join(repo, "android/ui-helper/src"), os.path.join(work, "src"))
    src = os.path.join(work, "src/dev/adb2/ui")

    def inject(name, after, code):
        path = os.path.join(src, name)
        with open(path) as f:
            text = f.read()
        assert text.count(after) == 1, (name, after)
        with open(path, "w") as f:
            f.write(text.replace(after, after + code))

    def on(flag):
        return f'new java.io.File("{FAULT}{flag}").exists()'

    inject("Shot.java", "private static byte[] capture() throws Exception {\n",
           f"if ({on('slow')}) Thread.sleep(17_000);\n"
           f"if ({on('toolarge')}) return new byte[ShotRules.MAX_PNG + 1];\n"
           f"if ({on('big')}) return new byte[15 << 20];\n")
    inject("Shot.java", "private static int dataspaceWord(Object shot) throws Exception {\n",
           f"if ({on('refuse')}) return 0;\n")
    inject("Shot.java", "private static IBinder only(long[] ids, Method byId) throws Exception {\n",
           f"if ({on('two')}) ids = new long[] {{1, 2}};\n")
    inject("ShotProbe.java", "public static void main(String[] args) {\n",
           f"if ({on('probe')}) System.exit(ShotRules.probeExit(new NoSuchMethodException()));\n"
           f"if ({on('killed')}) System.exit(137);\n"
           f"if ({on('probeslow')}) try {{ Thread.sleep(12_000); }} catch (InterruptedException e) {{}}\n")
    beside = os.path.dirname(os.path.abspath(jar))
    subprocess.run([sys.executable, "-I", os.path.join(repo, "android/ui-helper/shotlibs.py"), os.path.join(work, "src")]
                   + [os.path.join(beside, f"libadb2shot-{a}.so") for a in ("arm64-v8a", "x86_64")], check=True)
    classes = os.path.join(work, "classes")
    subprocess.run(["javac", "--release", "11", "-g:none", "-nowarn", "-cp", plat, "-d", classes]
                   + sorted(os.path.join(src, n) for n in os.listdir(src)), check=True, capture_output=True)
    built = [os.path.join(d, n) for d, _, names in os.walk(classes) for n in names]
    subprocess.run([os.path.join(sdk, "build-tools/37.0.0/d8"), "--release", "--min-api", "30", "--lib", plat,
                    "--output", work] + sorted(built), check=True, capture_output=True)
    out = os.path.join(tmp, "fault.jar")
    subprocess.run([sys.executable, "-I", os.path.join(repo, "android/ui-helper/mkjar.py"), work, out], check=True)
    return out


def flag(name, on):
    sh(f"touch {FAULT}{name}" if on else f"rm -f {FAULT}{name}")


def faults(jar):
    bad = fault_jar(jar)
    names = ("refuse", "slow", "toolarge", "big", "probe", "killed", "probeslow", "two")
    atexit.register(lambda: sh("rm -f " + " ".join(FAULT + n for n in names)))
    for n in names:
        flag(n, False)

    say("== a refused frame: typed unsupported, and the next shot works (invariant 3)")
    h = Helper(bad).ready(jar)
    c = h.conn()
    st, p = shot(c, 1)
    verdict("a shot works first", st == 0 and p.startswith(PNG), describe(st, p))
    flag("refuse", True)
    st, p = shot(c, 2)
    verdict("a non-sRGB frame is unsupported", st == 1 and p.startswith(b"unsupported\n"), describe(st, p))
    flag("refuse", False)
    st, p = shot(c, 3)
    verdict("the shot after a refused frame works", st == 0 and p.startswith(PNG), describe(st, p))

    say("== a reply over the frame limit (invariant 6)")
    flag("toolarge", True)
    st, p = shot(c, 4)
    verdict("it is a typed too_large on a live connection", st == 1 and p.startswith(b"too_large\n"), describe(st, p))
    flag("toolarge", False)
    st, p = shot(c, 5)
    verdict("the next shot on that connection works", st == 0 and p.startswith(PNG), describe(st, p))

    say("== a capture over the helper's limit: fails, and captures work again once it returns")
    flag("slow", True)
    t0 = time.time()
    st, p = shot(c, 6)
    verdict("it is capture_failed", st == 1 and p.startswith(b"capture_failed\n"), f"{time.time() - t0:.0f} s " + describe(st, p))
    flag("slow", False)
    time.sleep(5)  # the 17 s capture has ended by now
    st, p = shot(c, 7)
    verdict("a later shot works", st == 0 and p.startswith(PNG), describe(st, p))
    h.stop()

    say("== a token probe that dies: typed, remembered, and the helper lives (invariant 4)")
    flag("probe", True)
    adb("logcat", "-c")
    h = Helper(bad).install(jar)
    c = h.conn()
    answers = [shot(c, i) for i in range(1, 5)]
    verdict("every shot is unsupported", all(st == 1 and p.startswith(b"unsupported\n") for st, p in answers), describe(*answers[-1]))
    n = adb("logcat", "-d").stdout.count(b"Calling main entry dev.adb2.ui.ShotProbe")
    verdict("one probe process for four shots", n == 1, f"{n} probe processes")
    st, p = h.conn().call(0x20, (1000).to_bytes(4, "little"))
    verdict("the helper lives and dumps", h.alive() and st == 0 and b"<hierarchy" in p, str(st))
    flag("probe", False)
    h.stop()

    def probes():
        return adb("logcat", "-d").stdout.count(b"Calling main entry dev.adb2.ui.ShotProbe")

    say("== two displays at the first shot: unsupported while there are two, no longer")
    h = Helper(bad).install(jar)  # no token yet: the next shot looks it up
    flag("two", True)
    c = h.conn()
    st, p = shot(c, 1)
    verdict("two displays are unsupported", st == 1 and p.startswith(b"unsupported\n"), describe(st, p))
    flag("two", False)
    st, p = shot(c, 2)
    verdict("the shot with one display again works", st == 0 and p.startswith(PNG), describe(st, p))
    h.stop()

    for name, what in (("probeslow", "a probe past its limit"), ("killed", "a probe killed with rc 137")):
        say(f"== {what}: not asked again at once, tried again after the pause")
        flag(name, True)
        adb("logcat", "-c")
        h = Helper(bad).install(jar)
        c = h.conn()
        answers = [shot(c, i) for i in range(1, 4)]
        verdict(f"{what} is capture_failed", all(st == 1 and p.startswith(b"capture_failed\n") for st, p in answers),
                describe(*answers[-1]))
        verdict(f"{what}: one probe process for three shots", probes() == 1, f"{probes()} probe processes")
        flag(name, False)
        time.sleep(62)  # ShotRules.PROBE_RETRY_NANOS
        st, p = shot(c, 4)
        verdict(f"{what}: a shot after the pause works", st == 0 and p.startswith(PNG), describe(st, p))
        verdict(f"{what}: with one more probe process", probes() == 2, f"{probes()} probe processes")
        h.stop()

    say("== a slow but live reader is not cut off")
    flag("big", True)
    h = Helper(bad)
    c = h.conn()
    for i in range(1, 4):
        send_only(c, i)
    got = []
    try:
        for i in range(3):
            time.sleep(10)
            got.append(read_reply(c))
    except Exception as e:  # noqa: BLE001 (a cut connection is the failure looked for)
        say("  read failed:", type(e).__name__, e)
    verdict("three 15 MB replies arrive whole with 10 s pauses between reads",
            len(got) == 3 and all(st == 0 and n == 15 << 20 for st, n in got), str(got))
    h.stop()

    say("== a client that stops reading does not keep the helper alive past the stall limit")
    h = Helper(bad)
    c, r = h.conn(), h.conn()
    for i in range(1, 9):
        send_only(c, i)  # 120 MB of replies: more than any buffer on the way holds
    # ShotRules.SEND_STALL_MS is 20 s and 51 s has been measured until the process ends; the rest is margin
    t0 = time.time()
    statuses = set()
    time.sleep(3)
    try:
        while h.alive() and time.time() - t0 < 75:
            statuses.add(r.call(0x21)[0])
            time.sleep(3)
    except (OSError, AssertionError):
        time.sleep(2)  # the process ended under the request
    verdict("releases end the process once the stalled write is given up", not h.alive() and statuses <= {0},
            f"after {time.time() - t0:.0f} s, statuses {sorted(statuses)}, alive {h.alive()}")
    flag("big", False)
    h.stop()


def send_only(c, rid):
    """One shot request, without reading its reply."""
    f = struct.pack("<IBI", 5, 0x30, rid)
    c.s.sendall(f + hmac.new(c.k1, struct.pack("<Q", c.sc) + f, hashlib.sha256).digest())
    c.sc += 1


def read_reply(c):
    """(status, payload length) of the next reply, its MAC checked."""
    head = readn(c.s, 4)
    body = readn(c.s, struct.unpack("<I", head)[0])
    tag = readn(c.s, 32)
    assert hmac.compare_digest(tag, hmac.new(c.k2, struct.pack("<Q", c.rc) + head + body, hashlib.sha256).digest()), "mac"
    c.rc += 1
    return body[0], len(body) - 5


def matrix(jar, reps):
    say("== pixcmp against stock (stock/stock bracket and 1-pixel negative control in exact.sh)")
    restore = restore_rotation()
    asleep = "mWakefulness=Awake" not in sh("dumpsys power | grep -m1 mWakefulness=")
    h = Helper(jar).ready(jar)
    exact = os.path.join(HERE, "..", "screen-ui", "spawn", "exact.sh")
    cand = f"{sys.executable} -I {os.path.join(HERE, 'client.py')} {h.port} {h.secret_file} shot"
    launcher = sh("cmd package resolve-activity --brief -a android.intent.action.MAIN"
                  " -c android.intent.category.HOME").splitlines()[-1].split("/")[0]
    settings = "com.android.settings"
    wake = "input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; sleep 1; "
    scenes = [
        ("home", launcher, wake + "settings put system accelerometer_rotation 0; "
         "settings put system user_rotation 0; input keyevent HOME"),
        ("settings", settings, wake + "am start -W -a android.settings.SETTINGS >/dev/null"),
        ("landscape", settings, wake + "am start -W -a android.settings.SETTINGS >/dev/null; "
         "settings put system accelerometer_rotation 0; settings put system user_rotation 1"),
    ]
    only = os.environ.get("SHOT_SCENES")  # "home" or "home,settings": rerun a part
    def put_back():
        restore()
        if asleep:
            sh("input keyevent KEYCODE_SLEEP")

    atexit.register(put_back)  # for an interrupted run; a finished one calls it below
    for name, package, cmd in scenes:
        if only and name not in only.split(","):
            continue
        sh(cmd)
        time.sleep(4)
        d = os.path.join(outdir, name)
        check = f"{os.path.join(HERE, 'front.sh')} {serial} {package}"
        rc, out = run_exact([exact, serial, d, str(reps)], dict(os.environ, CANDIDATE=cand, ROUND_CHECK=check))
        say(f"-- {name} (exact.sh rc {rc})\n" + out)
        rows = [r.split("\t") for r in open(os.path.join(d, "exact.tsv")).read().splitlines()[1:]]

        # pixcmp prints JSON with diff_pixels, w and h; a rep counts only when the two stock shots agree
        def field(s, key):
            try:
                return json.loads(s).get(key, -1)  # -1: sizes differ
            except ValueError:
                return -1

        valid = [r for r in rows if r[1] == "candidate" and field(r[2], "diff_pixels") == 0]
        neg = [r for r in rows if r[0] == "negative-control"]
        verdict(f"{name}: every round ran", rc == 0)
        verdict(f"{name}: identical in every valid rep", bool(valid) and all(field(r[3], "diff_pixels") == 0 for r in valid),
                f"{len(valid)} valid of {reps}")
        for r in valid:
            if field(r[3], "diff_pixels") != 0:
                say(f"  rep {r[0]} differs: {r[4] if len(r) > 4 else ''}")
        if name == "landscape":
            verdict("landscape: the frames are wider than tall",
                    bool(valid) and all(field(r[2], "w") > field(r[2], "h") > 0 for r in valid))
        verdict(f"{name}: the oracle sees one pixel", bool(neg) and field(neg[0][2], "diff_pixels") == 1)
    put_back()
    atexit.unregister(put_back)  # only now: a signal during the restore runs it again at exit
    h.stop()


def run_exact(args, env):
    """exact.sh with its own cleanup left to it: it holds screen frames until its EXIT trap."""
    p = subprocess.Popen(args, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        out, err = p.communicate()
    finally:
        if p.poll() is None:
            p.terminate()
            p.communicate(timeout=60)
    return p.returncode, out.decode() + err.decode()[-800:]


def smoke(jar):
    since = sh("date '+%m-%d %H:%M:%S.000'")
    h = Helper(jar)
    c = h.conn()
    st, p = shot(c, 9)
    verdict("a fresh helper asks for the library", st == 1 and p.startswith(b"no_library\n"), describe(st, p))
    abi, sha, name = wanted(p)
    h.put(name, library(jar, abi, sha))
    for i in (1, 2):
        st, p = shot(c, i)
        size = "x".join(str(v) for v in struct.unpack(">II", p[16:24])) if p.startswith(PNG) else ""
        verdict(f"shot {i} is a PNG", st == 0 and p.startswith(PNG), describe(st, p) + " " + size)
    lines = h.maps()
    verdict(f"{name} is mapped executable from the helper's directory",
            any(f"{h.dir}/{name}" in m and " r-xp " in m for m in lines))
    route = "DisplayControl" if any("libandroid_servers.so" in m for m in lines) else "no DisplayControl in this process"
    say("  token route:", route)
    log_lines = adb("logcat", "-d", "-T", since).stdout.decode(errors="replace").splitlines()
    # on a borrowed phone another app's lines must not be saved: our own jar path and classes only
    keys = (h.dir + "/", "Calling main entry dev.adb2.")
    for m in [m for m in log_lines if any(k in m for k in keys)][:20]:
        say("  logcat:", m[19:240])
    h.stop()


def restore_rotation():
    """Reads both settings now and returns what puts them back, an unset one by deleting it."""
    names = ("user_rotation", "accelerometer_rotation")
    before = {n: sh(f"settings get system {n}") for n in names}
    if not all(v == "null" or v.isdigit() for v in before.values()):
        sys.exit(f"cannot read the rotation settings: {before}")

    def restore():
        # unset ones last: deleted any earlier, the write for the other setting brings them back
        for n, v in sorted(before.items(), key=lambda kv: kv[1] == "null"):
            sh(f"settings delete system {n}" if v == "null" else f"settings put system {n} {v}")
            # the window manager writes accelerometer_rotation itself after a user_rotation change:
            # written back to back, that write lands on top of ours (seen on the API 37 emulator)
            time.sleep(3)
        after = {n: sh(f"settings get system {n}") for n in names}
        verdict("rotation settings are as before", after == before, f"before {before} after {after}")

    return restore


def jarcost(old, new, rounds):
    state = os.path.join(tmp, "state")
    os.makedirs(state, mode=0o700)
    env = dict(os.environ, ADB2_STATE_DIR=state)

    def a2(b, *args):
        t = time.perf_counter()
        p = subprocess.run([b, "-s", serial, *args], capture_output=True, env=env, timeout=60)
        return p, (time.perf_counter() - t) * 1000

    def dump(b):
        """(ok, ms, detail) of one `ui dump` that only the helper may serve."""
        p, ms = a2(b, "--json", "--via", "agent", "ui", "dump")
        try:
            v = json.loads(p.stdout)
        except ValueError:
            v = {}
        ok = p.returncode == 0 and v.get("ok") is True and v.get("helper") == "started"
        return ok, ms, f"rc={p.returncode} helper={v.get('helper')} " + p.stderr.decode(errors="replace")[:200]

    def device_dir():
        with open(os.path.join(state, "secret"), "rb") as f:
            return "/data/local/tmp/adb2-ui-" + hashlib.sha256(f.read()).hexdigest()[:8]

    for b in (old, new):
        a2(b, "ui", "release")
        ok, _, detail = dump(b)
        verdict(f"{'old' if b == old else 'new'} adb2 dumps through a helper it started", ok, "" if ok else detail)
        a2(b, "ui", "release")
    atexit.register(lambda: sh(f"rm -rf {device_dir()}"))
    times = {}
    say("case\tround\tjar\tms\tload1")
    for case in ("present", "missing"):
        for i in range(rounds):
            for label, b in ([("old", old), ("new", new)] if i % 2 == 0 else [("new", new), ("old", old)]):
                a2(b, "ui", "release")
                if case == "missing":
                    sh(f"rm -f {device_dir()}/*.jar")
                else:
                    # make sure this binary's jar is there, then stop the helper again
                    dump(b)
                    a2(b, "ui", "release")
                time.sleep(1)
                ok, ms, detail = dump(b)
                if not ok:
                    verdict(f"{case} {label} round {i} was served by a started helper", False, detail)
                    continue
                times.setdefault((case, label), []).append(ms)
                say(f"{case}\t{i}\t{label}\t{ms:.0f}\t{os.getloadavg()[0]:.1f}")
        a2(new, "ui", "release")
    for k, v in sorted(times.items()):
        say(f"median {k[0]} {k[1]}: {statistics.median(v):.0f} ms (n={len(v)}, min {min(v):.0f}, max {max(v):.0f})")


say("mode", mode, "serial", serial, "HEAD",
    subprocess.run(["git", "-C", HERE, "rev-parse", "HEAD"], capture_output=True).stdout.decode().strip())
if mode == "invariants":
    invariants(rest[0])
elif mode == "faults":
    faults(rest[0])
elif mode == "smoke":
    smoke(rest[0])
elif mode == "matrix":
    matrix(rest[0], int(rest[2]) if len(rest) > 2 else 3)
elif mode == "jarcost":
    jarcost(rest[0], rest[1], int(rest[3]) if len(rest) > 3 else 10)
else:
    sys.exit(__doc__)
say("VERDICT", "PASS" if not failed else f"FAIL: {failed}")
sys.exit(1 if failed else 0)
