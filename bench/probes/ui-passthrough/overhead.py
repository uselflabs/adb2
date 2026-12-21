#!/usr/bin/env python3
"""#73 slice 2: cost of the uiautomator check when NO helper is alive.

Interleaved wall-clock runs of two adb2 binaries (BASE = origin/main before the change, HEAD =
the change) on the same private server and device, for a command that never mentions uiautomator
and for one that does (`shell uiautomator`, which prints its usage: the marker is read, found
absent, and the command runs as before). Round trips are unchanged by construction (no connect
without a live marker); this measures the wall-clock cost of the local check.

  PORT=51xx SERIAL=emulator-55xx BASE=path HEAD=path [BASE_REV=sha HEAD_REV=sha] [N=40] [OUT=dir] bench/probes/ui-passthrough/overhead.py

A command that names uiautomator always makes one connect-only probe (no helper: a "closed" answer
from adbd), so `shell uiautomator (usage)` measures that probe; the no-command `shell` reads the marker.
"""
import hashlib, json, os, statistics, subprocess, sys, tempfile, time

port, serial = os.environ["PORT"], os.environ["SERIAL"]
base, head = os.environ["BASE"], os.environ["HEAD"]
n = int(os.environ.get("N", "40"))
state = tempfile.mkdtemp()  # no helper, no marker
env = dict(os.environ, ANDROID_ADB_SERVER_PORT=port, ADB_USB="0", ANDROID_SERIAL=serial,
           ADB2_STATE_DIR=state)
env.pop("ADB2_VIA_LOG", None)
cases = {"shell true": ["shell", "true"], "shell uiautomator (usage)": ["shell", "uiautomator"],
         "shell, no command (stdin /dev/null)": ["shell"]}

def once(binary, args):
    t = time.perf_counter()
    r = subprocess.run([binary, *args], env=env, capture_output=True, stdin=subprocess.DEVNULL)
    # stdout, stderr and the exit status must all be the same
    return (time.perf_counter() - t) * 1000, (r.stdout, r.stderr, r.returncode)

res = {}
for name, args in cases.items():
    once(base, args); once(head, args)  # warm both
    samples = {"base": [], "head": []}
    same = True
    for _ in range(n):
        for tag, b in (("base", base), ("head", head)):
            ms, out = once(b, args)
            samples[tag].append(ms)
            if tag == "base": ref = out
            else: same &= out == ref
    res[name] = {k: {"median_ms": round(statistics.median(v), 2), "mean_ms": round(statistics.mean(v), 2),
                     "min_ms": round(min(v), 2), "max_ms": round(max(v), 2)} for k, v in samples.items()}
    res[name]["identical_output"] = same
    res[name]["median_delta_ms"] = round(res[name]["head"]["median_ms"] - res[name]["base"]["median_ms"], 2)
def sha(p): return hashlib.sha256(open(p, "rb").read()).hexdigest()
res["binaries"] = {"base": {"path": base, "rev": os.environ.get("BASE_REV"), "sha256": sha(base)},
                   "head": {"path": head, "rev": os.environ.get("HEAD_REV"), "sha256": sha(head)}}
res["compared"] = "stdout, stderr and exit status"
res["load1"] = os.getloadavg()[0]
res["n"] = n
out = os.environ.get("OUT")
if out:
    os.makedirs(out, exist_ok=True)
    json.dump(res, open(os.path.join(out, "overhead.json"), "w"), indent=2)
print(json.dumps(res, indent=2))
