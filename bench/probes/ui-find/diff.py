#!/usr/bin/env python3 -I
"""#73 slice 3: `adb2 ui find` against an independent parser, on several screens, with `cmp`.

  PORT=51xx SERIAL=emulator-55xx OUT=<dir outside the repo, or TAG=emulator> [ADB2=path] [ADB=path] python3 -I bench/probes/ui-find/diff.py

On each screen: a stock dump (the recipe `uiautomator dump F; cat F`), then `adb2 ui find` on the
helper route and on `--via stock` for a set of queries sampled from that dump, then a second stock
dump. The expected answer is computed from the stock dumps by Python's xml.etree (not by the code
under test) and rendered in the plain format; adb2's plain stdout must be `cmp`-equal to the
expectation from the dump before or the one after (the status-bar clock can tick between them), and
its `--json` matches must equal the same expectation field by field. No match: plain rc 1, JSON
status 20 with kind ui_no_match. FORCE_FAIL=1 damages one adb2 output so the run must report DIFFS>0 (the counter counts).
Needs a private server (ADB_USB=0); never port 5037.
"""
import json, os, re, shutil, subprocess, sys, tempfile, time, xml.etree.ElementTree as ET

PORT = os.environ["PORT"]
SERIAL = os.environ["SERIAL"]
# ParseInt(port, 1, 65535) as stock reads it, so 05037 is 5037 (client/commandline.cpp:1671, android-17.0.0_r2).
# Explicit checks, not `assert`: `python3 -O` would drop those.
def _refuse(why):
    print(why, file=sys.stderr)
    sys.exit(2)


try:
    _port = int(PORT)
except ValueError:
    _refuse("PORT must be a number")
if not 1 <= _port <= 65535:
    _refuse(f"PORT {PORT} is outside 1..65535")
if _port == 5037:
    _refuse("refusing port 5037")
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
ADB = os.environ.get("ADB", "adb")
ADB2 = os.environ.get("ADB2", os.path.join(ROOT, "target/release/adb2"))
OUT = os.environ.get("OUT")
# the result dir holds whole dumps (screen text): no default inside the repo; an emulator's screen is nobody's
if not OUT:
    sys.exit("set OUT=<a directory outside the repo> (the dumps hold screen text)")
OUT = os.path.abspath(OUT)
if OUT.startswith(ROOT + os.sep) and not os.environ.get("TAG", "").startswith("emulator"):
    sys.exit("OUT is inside the repo: use a directory outside it, or TAG=emulator for an emulator")
os.makedirs(OUT, exist_ok=True)
env = dict(os.environ, ANDROID_ADB_SERVER_PORT=PORT, ADB_USB="0")
for k in ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS", "ANDROID_SERIAL"):
    env.pop(k, None)
# the host secret lives outside the repo: a result dir is committed
STATE = tempfile.mkdtemp(prefix="adb2-find-diff-")
env["ADB2_STATE_DIR"] = STATE
FILE = "/data/local/tmp/adb2-find-diff.xml"
fails = 0


def own_dir():
    # `ui_helper::device_dir`: adb2-ui-<first 8 hex digits of sha256(secret)>: this run's secret only
    import hashlib
    try:
        return "/data/local/tmp/adb2-ui-" + hashlib.sha256(open(os.path.join(STATE, "secret"), "rb").read()).hexdigest()[:8]
    except OSError:
        return None


log = open(os.path.join(OUT, "summary.txt"), "w")


def say(*a):
    s = " ".join(str(x) for x in a)
    print(s)
    log.write(s + "\n")
    log.flush()


def run(cmd, **kw):
    return subprocess.run(cmd, env=env, capture_output=True, stdin=subprocess.DEVNULL, **kw)


def stock_dump():
    # stock's own recipe: remove the file first, so a failed dump can never read a stale one
    run([ADB, "-s", SERIAL, "shell", f"rm -f {FILE}"])
    d = run([ADB, "-s", SERIAL, "shell", f"uiautomator dump {FILE}"])
    x = run([ADB, "-s", SERIAL, "exec-out", f"cat {FILE}"]).stdout
    run([ADB, "-s", SERIAL, "shell", f"rm -f {FILE}"])
    assert x.startswith(b"<?xml"), (d.stdout, d.stderr)
    return x


def nodes_of(xml):
    out = []

    def walk(e, path):
        for i, c in enumerate(e.findall("node")):
            p = path + [i]
            out.append((p, c))
            walk(c, p)

    walk(ET.fromstring(xml), [])
    return out


def bounds_of(c):
    import re

    return [int(v) for v in re.fullmatch(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", c.get("bounds")).groups()]


def esc(v):
    return v.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n").replace("\r", "\\r")


def expect(xml, field, value, contains):
    attr = {"text": "text", "id": "resource-id", "desc": "content-desc"}[field]
    rows = []
    for p, c in nodes_of(xml):
        have = c.get(attr)
        if (value in have) if contains else (have == value):
            l, t, r, b = bounds_of(c)
            rows.append(
                dict(
                    path=p, text=c.get("text"), resource_id=c.get("resource-id"), content_desc=c.get("content-desc"),
                    cls=c.get("class"), package=c.get("package"), bounds=[l, t, r, b],
                    center=[l + (r - l) // 2, t + (b - t) // 2], clickable=c.get("clickable") == "true",
                    enabled=c.get("enabled") == "true", focused=c.get("focused") == "true",
                )
            )
    return rows


def plain(rows):
    return "".join(
        "{}\t{} {}\t{}\t{}\t{}\t{}\t{}\n".format(
            "/".join(map(str, r["path"])), *r["center"], ",".join(map(str, r["bounds"])),
            esc(r["cls"]), esc(r["resource_id"]), esc(r["text"]), esc(r["content_desc"]),
        )
        for r in rows
    ).encode()


def canon_json(m):
    return dict(
        path=m["path"], text=m["text"], resource_id=m["resource_id"], content_desc=m["content_desc"],
        cls=m["class"], package=m["package"], bounds=m["bounds"], center=m["center"],
        clickable=m["clickable"], enabled=m["enabled"], focused=m["focused"],
    )


def queries(xml):
    nodes = [c for _, c in nodes_of(xml)]
    qs = []
    texts = [c.get("text") for c in nodes if c.get("text") and ":" not in c.get("text")]
    for t in dict.fromkeys(texts):
        qs.append(("text", t, False))
        if len([q for q in qs if q[0] == "text" and not q[2]]) >= 2:
            break
    if texts:
        qs.append(("text", texts[0][: max(3, len(texts[0]) // 2)], True))
    ids = [c.get("resource-id") for c in nodes if c.get("resource-id")]
    if ids:
        qs.append(("id", ids[len(ids) // 2], False))
        qs.append(("id", ids[0].split("/")[-1], True))
    descs = [c.get("content-desc") for c in nodes if c.get("content-desc")]
    if descs:
        qs.append(("desc", descs[0], False))
    # a node whose visible bounds are inverted (clipped at the screen edge): the centre is the floor
    for c in nodes:
        l, t, r, b = bounds_of(c)
        if (t > b or l > r) and c.get("text"):
            qs.append(("text", c.get("text"), False))
            break
    qs.append(("text", "zz no such label zz", False))
    return qs


def adb2(args):
    return run([ADB2, "-s", SERIAL] + args)


def screen(name, cmd):
    if cmd:
        run([ADB, "-s", SERIAL, "shell"] + cmd)
    time.sleep(3.5)


screens = [
    ("home", ["input", "keyevent", "KEYCODE_HOME"]),
    ("settings", ["am", "start", "-W", "-a", "android.settings.SETTINGS"]),
    ("display", ["am", "start", "-W", "-a", "android.settings.DISPLAY_SETTINGS"]),
    ("sound", ["am", "start", "-W", "-a", "android.settings.SOUND_SETTINGS"]),
    ("apps", ["am", "start", "-W", "-a", "android.settings.APPLICATION_SETTINGS"]),
]
# `--version` is stock's (passed through); `--adb2-version` is the build under test
_sha = subprocess.run(["git", "-C", ROOT, "rev-parse", "HEAD"], capture_output=True).stdout.decode().strip()
say(f"adb2 build: {run([ADB2, '--adb2-version']).stdout.decode().strip()}  git: {_sha}  device: <serial>  port: {PORT}")
seen_screens = set()
total = 0
for name, cmd in screens:
    adb2(["ui", "release"])
    screen(name, cmd)
    before = stock_dump()
    open(os.path.join(OUT, f"{name}.before.xml"), "wb").write(before)
    qs = queries(before)
    # helper route first (it holds the slot), then the stock route, then stock's own dump again
    got = {}
    for route in ("agent", "stock"):
        if route == "stock":
            adb2(["ui", "release"])
        for i, (f, v, c) in enumerate(qs):
            a = ["--via", route, "ui", "find", f"--{f}", v] + (["--contains"] if c else [])
            p = adb2(a)
            j = adb2(["--json", "--via", route, "ui", "find", f"--{f}", v] + (["--contains"] if c else []))
            got[(route, i)] = (p, j)
    adb2(["ui", "release"])
    after = stock_dump()
    open(os.path.join(OUT, f"{name}.after.xml"), "wb").write(after)
    seen_screens.add(before)
    say(f"== {name}: {len(nodes_of(before))} nodes, {len(qs)} queries, dump before == after: {before == after}")
    for (route, i), (p, j) in got.items():
        f, v, c = qs[i]
        tag = f"{name}.{route}.{i}"
        exp = [(plain(expect(x, f, v, c)), expect(x, f, v, c)) for x in (before, after)]
        open(os.path.join(OUT, tag + ".expect-before.txt"), "wb").write(exp[0][0])
        open(os.path.join(OUT, tag + ".expect-after.txt"), "wb").write(exp[1][0])
        out_bytes = p.stdout
        if os.environ.get("FORCE_FAIL") and total == 0 and out_bytes:
            out_bytes += b"corrupt\n"  # proves the counter counts: one adb2 output is damaged
        open(os.path.join(OUT, tag + ".adb2.txt"), "wb").write(out_bytes)
        open(os.path.join(OUT, tag + ".adb2.json"), "wb").write(j.stdout)
        total += 1
        ok = False
        why = ""
        if not exp[0][1] and not exp[1][1]:
            env_j = json.loads(j.stdout)
            ok = (p.returncode, p.stdout, j.returncode, env_j["error"]["kind"], env_j["count"]) == (1, b"", 20, "ui_no_match", 0)
            why = "miss"
        else:
            env_j = json.loads(j.stdout)
            jm = [canon_json(m) for m in env_j.get("matches", [])]
            for e_plain, e_rows in exp:
                same_plain = subprocess.run(["cmp", "-s", os.path.join(OUT, tag + ".adb2.txt"), os.path.join(OUT, tag + (".expect-before.txt" if e_plain is exp[0][0] else ".expect-after.txt"))]).returncode == 0
                if same_plain and p.returncode == 0 and j.returncode == 0 and jm == [canon_json(dict(r, **{"class": r["cls"]})) for r in e_rows]:
                    ok = True
            why = f"{len(exp[0][1])} match(es)"
        if not ok:
            fails += 1
        say(f"  {route:5} {f:4} {'~' if c else '='} {v[:40]!r}: {'SAME' if ok else 'DIFF'} ({why}) via={json.loads(j.stdout).get('via')}")
adb2(["ui", "release"])
# the fresh secret made a fresh /data/local/tmp/adb2-ui-<hash>/: remove that one (never a neighbour's)
dd = own_dir()
if dd:
    run([ADB, "-s", SERIAL, "shell", f"rm -rf {dd}"])
    say(f"removed device dir {dd}")
shutil.rmtree(STATE, ignore_errors=True)
say(f"distinct screens: {len(seen_screens)}  comparisons: {total}  DIFFS={fails}")
sys.exit(1 if fails else 0)
