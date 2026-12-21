#!/usr/bin/env python3
"""#73 slice 2: what the uiautomator check costs.

Two adb2 binaries (BASE = the merge base with main, HEAD = the change) on the same private server
and device, wall-clock, one state dir WITH a host secret, so the probe really connects (without a
secret it returns before it opens a socket). Cases that need no helper are interleaved base/head:

  shell true                    no probe, no marker read: the parse only
  shell echo uiautomator        a probe that finds no helper (adbd answers "closed"); the cost of a
                                loose match, what every command naming uiautomator pays
  shell uiautomator (usage)     the same probe in front of a ~930 ms stock run
  shell, no command             the marker lookup (none): no connect

A served dump needs a live helper, which a stock `uiautomator dump` cannot share, so it cannot be
interleaved: BASE (stock, no helper) runs first as a block, then HEAD (helper live, warm) as a block.

Before timing, a counting proxy in front of the server shows that HEAD sends `localabstract:adb2-ui-`
for the two probe cases and BASE never does (`probe_seen` in the output).

  PORT=51xx SERIAL=emulator-55xx BASE=path HEAD=path [BASE_REV=sha HEAD_REV=sha] [N=40] [OUT=dir] \
    bench/probes/ui-passthrough/overhead.py
"""
import hashlib, json, os, socket, statistics, subprocess, tempfile, threading, time

port, serial = os.environ["PORT"], os.environ["SERIAL"]
base, head = os.environ["BASE"], os.environ["HEAD"]
n = int(os.environ.get("N", "40"))
state = tempfile.mkdtemp()
fd = os.open(os.path.join(state, "secret"), os.O_WRONLY | os.O_CREAT, 0o600)
os.write(fd, os.urandom(32)); os.close(fd)
env = dict(os.environ, ANDROID_ADB_SERVER_PORT=port, ADB_USB="0", ANDROID_SERIAL=serial,
           ADB2_STATE_DIR=state)
env.pop("ADB2_VIA_LOG", None)

def once(binary, args, e=env):
    t = time.perf_counter()
    r = subprocess.run([binary, *args], env=e, capture_output=True, stdin=subprocess.DEVNULL)
    # stdout, stderr and the exit status must all be the same
    return (time.perf_counter() - t) * 1000, (r.stdout, r.stderr, r.returncode)

def stats(v):
    q = statistics.quantiles(v, n=4)
    return {"median_ms": round(statistics.median(v), 2), "mean_ms": round(statistics.mean(v), 2),
            "min_ms": round(min(v), 2), "max_ms": round(max(v), 2),
            "p25_ms": round(q[0], 2), "p75_ms": round(q[2], 2)}

def proxy():
    """A forwarder to the adb server that records each smart-socket service requested."""
    seen = []
    ls = socket.socket(); ls.bind(("127.0.0.1", 0)); ls.listen(16)
    def pump(a, b, pend):
        try:
            while d := a.recv(65536):
                if pend is not None:
                    buf = pend[0] + d
                    pend[0] = b""
                    while len(buf) >= 4:
                        try: ln = int(buf[:4], 16)
                        except ValueError: break
                        if len(buf) < 4 + ln: pend[0] = buf; break
                        seen.append(buf[4:4 + ln].decode("latin1")); buf = buf[4 + ln:]
                b.sendall(d)
        except OSError:
            pass
        finally:
            for s in (a, b):
                try: s.shutdown(socket.SHUT_RDWR)
                except OSError: pass
    def accept():
        while True:
            c, _ = ls.accept()
            u = socket.create_connection(("127.0.0.1", int(port)))
            threading.Thread(target=pump, args=(c, u, [b""]), daemon=True).start()
            threading.Thread(target=pump, args=(u, c, None), daemon=True).start()
    threading.Thread(target=accept, daemon=True).start()
    return ls.getsockname()[1], seen

probe_seen = {}
pp, seen = proxy()
penv = dict(env, ANDROID_ADB_SERVER_PORT=str(pp))
for name, args in (("shell echo uiautomator", ["shell", "echo", "uiautomator"]),
                   ("shell uiautomator (usage)", ["shell", "uiautomator"]),
                   ("shell true", ["shell", "true"])):
    for tag, b in (("base", base), ("head", head)):
        seen.clear(); once(b, args, penv)
        probe_seen[f"{name} / {tag}"] = any(s.startswith("localabstract:adb2-ui-") for s in seen)

paired = {"shell true": ["shell", "true"], "shell echo uiautomator": ["shell", "echo", "uiautomator"],
          "shell uiautomator (usage)": ["shell", "uiautomator"],
          "shell, no command (stdin /dev/null)": ["shell"]}
res = {}
for name, args in paired.items():
    once(base, args); once(head, args)  # warm both
    samples = {"base": [], "head": []}
    same = True
    for _ in range(n):
        for tag, b in (("base", base), ("head", head)):
            ms, out = once(b, args)
            samples[tag].append(ms)
            if tag == "base": ref = out
            else: same &= out == ref
    res[name] = {k: stats(v) for k, v in samples.items()}
    res[name]["identical_output"] = same
    res[name]["median_delta_ms"] = round(res[name]["head"]["median_ms"] - res[name]["base"]["median_ms"], 2)
    res[name]["min_delta_ms"] = round(res[name]["head"]["min_ms"] - res[name]["base"]["min_ms"], 2)

dump = ["shell", "uiautomator", "dump", "/sdcard/adb2-overhead.xml"]
bs = [once(base, dump)[0] for _ in range(n)]
subprocess.run([head, "ui", "dump"], env=env, capture_output=True, stdin=subprocess.DEVNULL)  # starts the helper
once(head, dump)
hs = [once(head, dump)[0] for _ in range(n)]
subprocess.run([head, "ui", "release"], env=env, capture_output=True, stdin=subprocess.DEVNULL)
subprocess.run(["adb", "shell", "rm", "-f", "/sdcard/adb2-overhead.xml"], env=env, capture_output=True)
res["served dump (blocks: base stock without a helper, then head with the helper live)"] = {
    "base": stats(bs), "head": stats(hs)}

def sha(p): return hashlib.sha256(open(p, "rb").read()).hexdigest()
res["binaries"] = {"base": {"path": base, "rev": os.environ.get("BASE_REV"), "sha256": sha(base)},
                   "head": {"path": head, "rev": os.environ.get("HEAD_REV"), "sha256": sha(head)}}
res["probe_seen"] = probe_seen
res["secret_seeded"] = True
res["compared"] = "stdout, stderr and exit status"
res["load1"] = os.getloadavg()[0]
res["n"] = n
out = os.environ.get("OUT")
if out:
    os.makedirs(out, exist_ok=True)
    json.dump(res, open(os.path.join(out, "overhead.json"), "w"), indent=2)
print(json.dumps(res, indent=2))
assert probe_seen["shell echo uiautomator / head"] and not probe_seen["shell echo uiautomator / base"] \
    and not probe_seen["shell true / head"], "the probe did not run where it should (or ran where it should not)"
