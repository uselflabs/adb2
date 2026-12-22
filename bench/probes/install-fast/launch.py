#!/usr/bin/env python3
"""Does a fast install only move its cost to the first launch? (#69)

Usage: launch.py --serial S --apk V1 --apk V2 --pkg P --activity A --out DIR [--rounds N] [--arms a,b]

Times, for each arm: the install call, then `am start -W`, then the fixture's `adb2-first-frame` log
line (printed once the first Dart frame is rasterized; Flutter logs no "Fully drawn" here). The device's base.apk is hashed only after that: hashing reads every block, so doing it first
would hide work an incremental install deferred. For incremental arms it also records whether
stock's `adb inc-server` outlived the call, because until it exits the app needs the link.
Arm `phases` runs install-create / -write / -commit one by one, streamed from the host, to show
whether the time is in the write or in the commit. APK layout and safety rules as in split.py.
A round waits for load1 < --max-load; a row that ends above it is kept but not counted.
"""
import argparse, hashlib, json, os, re, statistics, subprocess, sys, time

p = argparse.ArgumentParser()
p.add_argument("--serial", required=True)
p.add_argument("--apk", action="append", required=True)
p.add_argument("--pkg", required=True)
p.add_argument("--activity", required=True)
p.add_argument("--out", required=True)
p.add_argument("--rounds", type=int, default=4)
p.add_argument("--arms", default="stock,incremental,phases,stock2")
p.add_argument("--max-load", type=float, default=8)
p.add_argument("--label", default="device")
a = p.parse_args()
port = os.environ.get("ANDROID_ADB_SERVER_PORT", "")
if not port.isdigit() or port == "5037":
    sys.exit("set ANDROID_ADB_SERVER_PORT to a private port")
if len(a.apk) != 2 or any(os.path.exists(f + ".idsig") for f in a.apk):
    sys.exit("give --apk twice, with no .idsig beside them (it makes the stock arm incremental)")
ADB = [os.environ.get("ADB_BIN", os.path.expanduser("~/Library/Android/sdk/platform-tools/adb")), "-s", a.serial]
SHA = [hashlib.sha256(open(f, "rb").read()).hexdigest() for f in a.apk]


def adb(*args, stdin=None):
    return subprocess.run(ADB + list(args), capture_output=True, text=True, timeout=180, stdin=stdin)


def sh(cmd):
    return adb("shell", cmd).stdout.strip()


def ms(t):
    return round((time.perf_counter() - t) * 1000, 1)


def inc_server(path):
    return subprocess.run(["pgrep", "-f", f"inc-server.*{re.escape(path)}"], capture_output=True).returncode == 0


def run(arm, n):
    f, row = a.apk[n], {}
    adb("logcat", "-c")
    t = time.perf_counter()
    if arm in ("stock", "stock2"):
        r = adb("install", "-r", "-t", f)
    elif arm == "incremental":
        f = os.path.join(os.path.dirname(f), "inc", os.path.basename(f))
        r = adb("install", "--incremental", "-r", "-t", f)
    elif arm == "phases":
        size = os.path.getsize(f)
        sid = re.search(r"\[(\d+)\]", sh(f"cmd package install-create -r -t -S {size}"))[1]
        row["create_ms"], t1 = ms(t), time.perf_counter()
        with open(f, "rb") as src:
            # shell v2 without a tty is binary-safe and returns only after the device's reply
            w = adb("shell", f"cmd package install-write -S {size} {sid} base.apk -", stdin=src)
        if "Success" not in w.stdout:
            sys.exit(f"install-write failed: {w.stdout}{w.stderr}")
        row["write_ms"], t2 = ms(t1), time.perf_counter()
        r = adb("shell", f"cmd package install-commit {sid}")
        row["commit_ms"] = ms(t2)
    else:
        sys.exit(f"unknown arm {arm}")
    row["install_ms"], row["rc"] = ms(t), r.returncode
    # device-side timeline of the install, to attribute commit time (verifier, dexopt)
    row["log"] = [l for l in sh("logcat -d -v time").splitlines()
                  if re.search(r"dex2oat|artd|installd|PackageManager|PackageInstaller|Verif", l)][-80:]
    if arm == "incremental":
        row["server_outlived_call"] = inc_server(f)
    adb("logcat", "-c")
    t3 = time.perf_counter()
    out = sh(f"am start -W -n {a.pkg}/{a.activity}")
    m = re.search(r"TotalTime: (\d+)", out)
    row["displayed_ms"] = int(m[1]) if m else None
    while time.perf_counter() - t3 < 15:
        if "adb2-first-frame" in sh("logcat -d -s flutter:I"):
            row["first_frame_ms"] = ms(t3)
            row["total_ms"] = ms(t)
            break
        time.sleep(0.05)
    else:
        sys.exit(f"no adb2-first-frame marker after 15 s: {(r.stdout + r.stderr + out)[-300:]}")
    if arm == "incremental":
        while inc_server(f) and time.perf_counter() - t < 60:
            time.sleep(0.05)
        row["server_gone_ms"] = ms(t)
    base = sh(f"pm path {a.pkg}").splitlines()[0].removeprefix("package:")
    got = sh(f"sha256sum {base}")[:64]
    row["ok"] = got == SHA[n] and sh(f"run-as {a.pkg} cat marker") == "kept" and "total_ms" in row
    if not row["ok"]:
        row["output"] = (r.stdout + r.stderr + out)[-400:].replace(a.serial, "<serial>")
    return row, (SHA.index(got) if got in SHA else 1 - n)


if sh(f"pm path {a.pkg}"):
    sys.exit(f"{a.pkg} is already installed; refusing to touch it")
os.makedirs(a.out, exist_ok=True)
rows, arms = [], a.arms.split(",")
try:
    r = adb("install", "-t", a.apk[0])
    if "Success" not in r.stdout:
        sys.exit(f"first install failed: {r.stdout}{r.stderr}")
    sh(f"run-as {a.pkg} sh -c 'echo kept > marker'")
    cur = 0
    for rnd in range(a.rounds):
        for _ in range(20):
            if os.getloadavg()[0] < a.max_load:
                break
            time.sleep(3)
        k = rnd % len(arms)
        for arm in arms[k:] + arms[:k]:
            row, cur = run(arm, 1 - cur)
            row = {"round": rnd, "arm": arm, "load1": round(os.getloadavg()[0], 1), **row}
            row["counted"] = row["ok"] and row["load1"] < a.max_load
            rows.append(row)
finally:
    adb("uninstall", a.pkg)
json.dump({"meta": {"label": a.label, "sdk": sh("getprop ro.build.version.sdk"),
                    "incremental_feature": sh("pm list features | grep incremental"),
                    "bytes": [os.path.getsize(f) for f in a.apk]}, "rows": rows},
          open(f"{a.out}/launch.json", "w"), indent=1)
for arm in arms:
    mine = [r for r in rows if r["arm"] == arm]
    ok = [r for r in mine if r["counted"]]
    keys = ["install_ms", "create_ms", "write_ms", "commit_ms", "displayed_ms", "first_frame_ms", "total_ms", "server_gone_ms"]
    med = {k: round(statistics.median(r[k] for r in ok)) for k in keys if ok and all(r.get(k) is not None for r in ok)}
    bad = next((r["output"] for r in mine if "output" in r), "")
    print(f"{arm:12} counted={len(ok)}/{len(mine)} {med} outlived={sum(r.get('server_outlived_call', False) for r in mine)} {bad[:300]}")
