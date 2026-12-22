#!/usr/bin/env python3
"""Diagnosis for #169, never a verdict: where the extra time of a WARM `ui dump` with the new helper
jar comes from. Exploratory: load is recorded, not gated.

  python3 -I bench/probes/ui-helper/warm_diag.py jars NEW_JAR OLD_JAR OUTDIR
      writes dexonly.jar (new dex, no libraries) and padded.jar (old dex, filled to the new size)
  python3 -I bench/probes/ui-helper/warm_diag.py run TAG (SERIAL PORT | phone MODEL) REPS CALLS GAP_MS ARM=BINARY...
      the first arm is the base; `phone` finds the device by model on 5146 and needs PHONE_LEASE=1

One rep: each arm (the order rotates) starts its helper with one untimed `ui dump`, then makes CALLS
fresh `ui dump --via agent` processes, each GAP_MS after the last. The time of the starting call is
neither kept nor shown (#169: no early look at the cold difference). Phases come from ADB2_PHASE_LOG:
  spawn      spawn -> main                          process start (binary size)
  preconnect main -> tcp_start                      the secret, the jar hash of `open`
  connect    tcp_start -> service_okay              adb server, adbd, the helper's accept queue
  handshake  service_okay -> req_sent               the helper's greeting and proof
  dump       req_sent -> reply                      the helper's dump and the way back
  exit       reply -> process gone
Each difference is arm - base inside a rep, as the median over the calls of a bin; printed is the
median over the reps and their quartiles. The helper's own logcat lines that name a GC are counted.
"""
import csv, hashlib, os, re, shutil, signal, socket, statistics as st, subprocess, sys, tempfile, time, zipfile

if len(sys.argv) < 5:
    sys.exit(__doc__)
if sys.argv[1] == "jars":
    new, old, out = sys.argv[2:5]
    os.makedirs(out, exist_ok=True)

    def pack(path, dex, fill):
        with zipfile.ZipFile(path, "w") as z:
            for name, data in (("classes.dex", dex),) + ((("lib/pad.bin", fill),) if fill else ()):
                zi = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                zi.external_attr, zi.create_system = 0o644 << 16, 3
                pad = -(z.fp.tell() + 30 + len(name) + 4) % 4  # the dex on 4 bytes, as mkjar.py
                zi.extra = (0xD935).to_bytes(2, "little") + pad.to_bytes(2, "little") + bytes(pad)
                z.writestr(zi, data)

    dex = {n: zipfile.ZipFile(p).read("classes.dex") for n, p in (("new", new), ("old", old))}
    pack(f"{out}/dexonly.jar", dex["new"], b"")
    pack(f"{out}/padded.jar", dex["old"], os.urandom(os.path.getsize(new) - os.path.getsize(old)))
    for n in ("dexonly", "padded"):
        print(n, os.path.getsize(f"{out}/{n}.jar"), hashlib.sha256(open(f"{out}/{n}.jar", "rb").read()).hexdigest())
    sys.exit()

tag, serial, third, reps, calls, gap = sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]), int(sys.argv[6]), float(sys.argv[7])
arms = dict(a.split("=", 1) for a in sys.argv[8:])
base = next(iter(arms))
phone = serial == "phone"
port = 5146 if phone else int(third)
if phone and os.environ.get("PHONE_LEASE") != "1":
    sys.exit("the phone needs its lease: PHONE_LEASE=1")
if not phone and not 5130 <= port <= 5145:
    sys.exit("PORT must be yours, 5130-5145")
try:
    socket.create_connection(("127.0.0.1", port), 2).close()
except OSError:
    sys.exit(f"no adb server on {port}")
state = tempfile.mkdtemp(prefix="adb2-warm-")
env = {k: v for k, v in os.environ.items() if not k.startswith("ADB2_") and k not in
       ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS", "ANDROID_SERIAL")}
env.update(ANDROID_ADB_SERVER_PORT=str(port), ADB_USB="0", ADB2_STATE_DIR=state)


def run(*a, **e):
    return subprocess.run(a, capture_output=True, stdin=subprocess.DEVNULL, env=dict(env, **e), timeout=60)


if phone:
    ls = run("adb", "devices", "-l").stdout.decode().splitlines()
    m = [l.split()[0] for l in ls if f"model:{third.replace('-', '_')}" in l.split() and " device " in l]
    if len(m) != 1:
        sys.exit(f"{len(m)} ready devices of model {third}")
    serial = m[0]
sh = lambda c: run("adb", "-s", serial, "shell", c).stdout.decode(errors="replace").replace("\r", "").strip()
adb2 = lambda arm, *a, **e: run(arms[arm], "-s", serial, *a, **e)
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../results/ui-warm-diag", time.strftime("%Y%m%d-%H%M%S") + "-" + tag)
os.makedirs(out)
log = open(f"{out}/summary.txt", "w")


def say(s):
    s = str(s).replace(serial, "<serial>") if phone else str(s)
    s = s.replace(os.path.expanduser("~"), "~")
    print(s, flush=True)
    log.write(s + "\n")
    log.flush()


def cleanup():
    adb2(base, "ui", "release")
    try:
        d = "/data/local/tmp/adb2-ui-" + hashlib.sha256(open(f"{state}/secret", "rb").read()).hexdigest()[:8]
        sh(f"rm -rf {d}")
    except OSError:
        pass
    shutil.rmtree(state, True)


def main():
    PH = ["spawn", "preconnect", "connect", "handshake", "dump", "exit", "total"]
    BINS = [("1", 1, 1), ("2-3", 2, 3), ("4-10", 4, 10), (f"11-{calls}", 11, calls)]
    BINS = [(f"{lo}-{min(hi, calls)}" if hi > lo else n, lo, min(hi, calls)) for n, lo, hi in BINS if lo <= calls]
    helpers = "grep -l '[d]ev.adb2.ui.UiHelper' /proc/[0-9]*/cmdline 2>/dev/null"
    say(f"warm diagnosis ({tag}), {reps} reps x {calls} calls, gap {gap:.0f} ms, load1 at start {os.getloadavg()[0]:.1f}")
    for a, b in arms.items():
        say(f"  {a}: {os.path.getsize(b)} bytes, sha256 {hashlib.sha256(open(b, 'rb').read()).hexdigest()[:16]}")
    rows, gcs = [], {a: [] for a in arms}
    names = list(arms)
    for rep in range(reps):
        sh("input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard")
        for a in names[rep % len(names):] + names[:rep % len(names)]:
            adb2(a, "ui", "release")
            for _ in range(50):
                if not sh(helpers):
                    break
                time.sleep(0.1)
            else:
                sys.exit("a UI helper is still running")
            time.sleep(0.5)
            r = adb2(a, "ui", "dump", "--via", "agent")
            if b"</hierarchy>" not in r.stdout:
                sys.exit(f"{a}: no dump: {r.stderr.decode(errors='replace')[:200].replace(serial, '<serial>')}")
            pid = re.sub(r"\D", "", sh(helpers).split("\n")[0])
            for c in range(1, calls + 1):
                time.sleep(gap / 1000)
                mk = f"{state}/marks"
                if os.path.exists(mk):
                    os.unlink(mk)
                t0 = time.time_ns()
                r = adb2(a, "ui", "dump", "--via", "agent", ADB2_PHASE_LOG=mk)
                t1 = time.time_ns()
                m = {}
                n = [l.split() for l in open(mk)]
                for k, v in n:
                    m.setdefault(k, int(v))
                if b"</hierarchy>" not in r.stdout or sum(k == "service_okay" for k, _ in n) != 1:
                    sys.exit(f"{a}: call {c} was not served by the running helper")
                p = [t0, m["main"], m["tcp_start"], m["service_okay"], m["req_sent"], m["reply"], t1]
                rows.append(dict(rep=rep, arm=a, call=c, load1=round(os.getloadavg()[0], 1),
                                 **{k: (y - x) / 1e6 for k, x, y in zip(PH, p, p[1:])}, total=(t1 - t0) / 1e6))
            gcs[a].append(len([l for l in sh(f"logcat -d --pid={pid}").splitlines() if re.search(r"\bGC\b", l)]))
    with open(f"{out}/calls.tsv", "w") as f:
        w = csv.DictWriter(f, rows[0].keys(), delimiter="\t")
        w.writeheader()
        w.writerows({k: f"{v:.3f}" if isinstance(v, float) and k != "load1" else v for k, v in r.items()} for r in rows)
    say(f"load1 at end {os.getloadavg()[0]:.1f}; GC lines in the helper's log, median per start: "
        + ", ".join(f"{a} {st.median(v):g}" for a, v in gcs.items()))
    med = lambda a, rep, lo, hi, k: st.median(r[k] for r in rows if r["arm"] == a and r["rep"] == rep and lo <= r["call"] <= hi)
    say("\n| arm - base | calls | " + " | ".join(PH) + " |\n|---|---|" + "---:|" * len(PH))
    for name, lo, hi in BINS:
        say(f"| {base} itself, ms | {name} | " + " | ".join(f"{st.median(med(base, i, lo, hi, k) for i in range(reps)):.2f}" for k in PH) + " |")
    for a in names[1:]:
        for name, lo, hi in BINS:
            cells = []
            for k in PH:
                d = [med(a, i, lo, hi, k) - med(base, i, lo, hi, k) for i in range(reps)]
                q = st.quantiles(d, n=4) if reps > 1 else [d[0]] * 3
                cells.append(f"{st.median(d):+.2f} ({q[0]:+.2f}..{q[2]:+.2f})")
            say(f"| {a} | {name} | " + " | ".join(cells) + " |")
    say("results: bench/results/ui-warm-diag/" + os.path.basename(out))


for s in (signal.SIGINT, signal.SIGTERM):
    signal.signal(s, lambda n, _: sys.exit(128 + n))
try:
    main()
except subprocess.TimeoutExpired:  # its text holds the command line, so the serial
    say("stopped: a command took over 60 s")
finally:
    cleanup()
