#!/usr/bin/env python3
"""Where the time of `adb install -r` of a changed debug APK goes, and what stock's own modes cost (#69).

Usage: split.py --serial S --apk V1 --apk V2 --pkg P --out DIR [--rounds N] [--arms a,b] [--label L]

Needs ANDROID_ADB_SERVER_PORT (a private port). The two APKs are builds of one package with one
signature that differ in content. Every timed install switches to the build that is not installed,
so none is a same-bytes reinstall. Arms rotate per round, so drift hits all of them alike.
Each install is checked, outside the timed region, by the sha256 of the device's base.apk and by a
file in the app's data dir that must survive. A failed check is recorded and its time is dropped.
The `incremental` arm reads the same APK plus its .idsig from an `inc/` folder beside it: an .idsig
next to the APK would silently turn stock's default install into an incremental one.
The package must be absent at the start (refused otherwise) and is uninstalled at the end.
"""
import argparse, hashlib, json, os, statistics, subprocess, sys, time

p = argparse.ArgumentParser()
p.add_argument("--serial", required=True)
p.add_argument("--apk", action="append", required=True)
p.add_argument("--pkg", required=True)
p.add_argument("--out", required=True)
p.add_argument("--rounds", type=int, default=5)
p.add_argument("--arms", default="stock,noprobe,push,pm_file,rebuild,fastdeploy,incremental,stock2")
p.add_argument("--label", default="device")
a = p.parse_args()
port = os.environ.get("ANDROID_ADB_SERVER_PORT", "")
if not port.isdigit() or port == "5037":
    sys.exit("set ANDROID_ADB_SERVER_PORT to a private port")
if any(os.path.exists(f + ".idsig") for f in a.apk):
    sys.exit("an .idsig beside the APK makes the stock arm incremental; move it to inc/")
if len(a.apk) != 2:
    sys.exit("give --apk twice")
ADB = [os.environ.get("ADB_BIN", os.path.expanduser("~/Library/Android/sdk/platform-tools/adb")), "-s", a.serial]
SHA = [hashlib.sha256(open(f, "rb").read()).hexdigest() for f in a.apk]
SIZE = [os.path.getsize(f) for f in a.apk]
TMP = "/data/local/tmp/adb2-t69"
NOPROBE = {"ADB_INSTALL_DEFAULT_INCREMENTAL": "0"}


def adb(*args, env=None):
    return subprocess.run(ADB + list(args), capture_output=True, text=True, timeout=180,
                          env={**os.environ, **(env or {})})


def sh(cmd):
    return adb("shell", cmd).stdout.strip()


def base():
    return sh(f"pm path {a.pkg}").splitlines()[0].removeprefix("package:")


def install(arm, n):
    """The command an arm times, for target build n."""
    f = a.apk[n]
    if arm in ("stock", "stock2"):
        return adb("install", "-r", "-t", f)
    if arm == "noprobe":
        return adb("install", "-r", "-t", f, env=NOPROBE)
    if arm == "push":
        return adb("push", f, f"{TMP}/push.apk")
    if arm == "pm_file":
        return adb("shell", f"pm install -r -t {TMP}/{n}.apk")
    if arm == "rebuild":
        # Upper bound of any delta scheme: the bytes are already on the device and are streamed
        # into the same session API, nothing crosses the link.
        return adb("shell", f"cat {TMP}/{n}.apk | cmd package install -r -t -S {SIZE[n]}")
    if arm == "fastdeploy":
        return adb("install", "--fastdeploy", "--no-incremental", "-r", "-t", f)
    if arm == "incremental":
        return adb("install", "--incremental", "-r", "-t", os.path.join(os.path.dirname(f), "inc", os.path.basename(f)))
    sys.exit(f"unknown arm {arm}")


if sh(f"pm path {a.pkg}"):
    sys.exit(f"{a.pkg} is already installed; refusing to touch it")
os.makedirs(a.out, exist_ok=True)
rows, arms = [], a.arms.split(",")
meta = {"label": a.label, "sdk": sh("getprop ro.build.version.sdk"), "bytes": SIZE,
        "adb": subprocess.run(ADB[:1] + ["version"], capture_output=True, text=True).stdout.splitlines()[1],
        "load_start": os.getloadavg()}
try:
    sh(f"mkdir -p {TMP}")
    for n in (0, 1):
        adb("push", a.apk[n], f"{TMP}/{n}.apk")
    r = adb("install", "-t", a.apk[0])
    if "Success" not in r.stdout:
        sys.exit(f"first install failed: {r.stdout}{r.stderr}")
    sh(f"run-as {a.pkg} sh -c 'echo kept > marker'")
    cur = 0
    for rnd in range(a.rounds):
        k = rnd % len(arms)
        for arm in arms[k:] + arms[:k]:
            n = 1 - cur
            t = time.perf_counter()
            r = install(arm, n)
            ms = (time.perf_counter() - t) * 1000
            row = {"round": rnd, "arm": arm, "ms": round(ms, 1), "rc": r.returncode, "load1": round(os.getloadavg()[0], 1)}
            if arm == "push":
                row["ok"] = sh(f"sha256sum {TMP}/push.apk")[:64] == SHA[n]
            else:
                got = sh(f"sha256sum {base()}")[:64]
                row["ok"] = got == SHA[n] and sh(f"run-as {a.pkg} cat marker") == "kept"
                cur = SHA.index(got) if got in SHA else cur
            if not row["ok"]:
                row["output"] = (r.stdout + r.stderr)[-400:].replace(a.serial, "<serial>")
            rows.append(row)
finally:
    adb("uninstall", a.pkg)
    sh(f"rm -rf {TMP}")
meta["load_end"] = os.getloadavg()
json.dump({"meta": meta, "rows": rows}, open(f"{a.out}/split.json", "w"), indent=1)
print(json.dumps(meta))
ref = [r["ms"] for r in rows if r["arm"] == "stock" and r["ok"]]
for arm in arms:
    ok = [r["ms"] for r in rows if r["arm"] == arm and r["ok"]]
    bad = [r for r in rows if r["arm"] == arm and not r["ok"]]
    line = f"{arm:12} n={len(ok)} failed={len(bad)}"
    if ok:
        line += f" median={statistics.median(ok):.0f} min={min(ok):.0f} max={max(ok):.0f} ms"
        if ref:
            line += f"  stock/arm={statistics.median(ref) / statistics.median(ok):.2f}x"
    print(line, bad[0].get("output", "")[:300] if bad else "")
