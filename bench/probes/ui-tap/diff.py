#!/usr/bin/env python3 -I
"""#37 PR 1: the effect of `adb2 ui tap` / `ui type` against the stock recipe, with `cmp`.

  PORT=51xx SERIAL=emulator-55xx OUT=<dir> [ADB2=path] [ADB=path] [FORCE_FAIL=1] python3 -I bench/probes/ui-tap/diff.py

Emulator only (it drives Settings' Private DNS dialog and never presses Save). For every case the
screen is reset, the action is done by the stock recipe (`uiautomator dump`, parse by
xml.etree, `adb shell input ...`) and then by adb2 on each route, and the screen afterwards (a stock
dump reduced to the attributes below) must be `cmp`-equal to the stock recipe's. Each case also has
to change the screen, so a no-op cannot pass. FORCE_FAIL=1 damages one adb2 result: the run must
report DIFFS>0 (the counter counts). Needs a private server (ADB_USB=0); never port 5037.
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile


def refuse(why):
    print(why, file=sys.stderr)
    sys.exit(2)


PORT, SERIAL, OUT = os.environ.get("PORT", ""), os.environ.get("SERIAL", ""), os.environ.get("OUT", "")
if not PORT.isdigit() or int(PORT) == 5037 or not 1 <= int(PORT) <= 65535:
    refuse("set PORT to a private adb server port (not 5037)")
if not SERIAL.startswith("emulator-"):
    refuse("set SERIAL to an emulator (this drives and changes Settings screens)")
if not OUT:
    refuse("set OUT=<result dir>")
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
ADB = os.environ.get("ADB", "adb")
ADB2 = os.environ.get("ADB2", os.path.join(ROOT, "target/release/adb2"))
os.environ.update(ANDROID_ADB_SERVER_PORT=PORT, ADB_USB="0", ADB2_STATE_DIR=tempfile.mkdtemp(prefix="adb2-tap-diff-"))
for k in ("ADB_SERVER_SOCKET", "ANDROID_ADB_SERVER_ADDRESS", "ANDROID_SERIAL", "ADB2_JSON"):
    os.environ.pop(k, None)
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import screen  # noqa: E402

os.makedirs(OUT, exist_ok=True)
log = open(os.path.join(OUT, "summary.txt"), "w")
diffs = cases = 0


def say(s):
    print(s)
    log.write(s + "\n")
    log.flush()


def adb2(args, stdin_serial=True):
    r = subprocess.run([ADB2, "-s", SERIAL] + args, capture_output=True, stdin=subprocess.DEVNULL, timeout=120)
    return r.returncode, r.stdout, r.stderr


def release():
    # stock `uiautomator dump` is killed while our helper holds the slot
    adb2(["ui", "release"])


KEEP = ("class", "resource-id", "text", "checked", "enabled", "focused", "bounds")


def state():
    release()
    return "".join("\t".join(n.get(k, "") for k in KEEP) + "\n" for n in screen.dump().iter("node")).encode()


def cmp(name, a, b):
    pa, pb = os.path.join(OUT, name + ".stock"), os.path.join(OUT, name + ".adb2")
    open(pa, "wb").write(a)
    open(pb, "wb").write(b)
    same = subprocess.run(["cmp", "-s", pa, pb]).returncode == 0
    if same:
        os.remove(pa)
        os.remove(pb)
    return same


def verdict(name, ok, extra=""):
    global diffs, cases
    cases += 1
    diffs += not ok
    say(f"  {'same' if ok else 'DIFF'}  {name} {extra}")


ROUTES = {"auto": [], "stock": ["--via", "stock"], "agent": ["--via", "agent"]}
force = os.environ.get("FORCE_FAIL") == "1"

screen.open_dialog()


def reset_tap(target_reset):
    release()
    screen.tap(screen.find(screen.dump(), resource_id=target_reset)[0])


say("# ui tap: state after the tap, stock recipe against adb2")
for label, reset_id, sel, selector in [
    ("radio-by-id", screen.OFF, ["--id", screen.AUTO], {"resource_id": screen.AUTO}),
    ("radio-by-text", screen.AUTO, ["--text", "Off"], {"text": "Off"}),
    ("label-by-contains", screen.OFF, ["--text", "provider hostname", "--contains"], {"resource_id": screen.HOST}),
]:
    reset_tap(reset_id)
    before = state()
    node = screen.find(screen.dump(), **selector)[0]
    screen.tap(node)
    ref = state()
    verdict(f"{label} stock recipe changes the screen", ref != before)
    for route, via in ROUTES.items():
        reset_tap(reset_id)
        release()
        rc, out, err = adb2(["--json"] + via + ["ui", "tap"] + sel)
        env = json.loads(out)
        got = state()
        if force:
            got, force = got.replace(b"true", b"false", 1), False
        ok = cmp(f"{label}-{route}", ref, got) and rc == 0 and env["tapped"] == list(screen.center(node))
        verdict(f"{label} [{route}]", ok, f"via={env.get('via')} act_via={env.get('act_via')} tapped={env.get('tapped')} {err.decode()[:100]}")

say("# ui type: field content after typing")
screen.tap(screen.find(screen.dump(), resource_id=screen.HOST)[0])
screen.tap(screen.find(screen.dump(), resource_id=screen.FIELD)[0])


def clear():
    release()
    screen.sh("input keycombination 113 29; input keyevent 67")


def field():
    release()
    n = screen.find(screen.dump(), resource_id=screen.FIELD)[0]
    assert n.get("focused") == "true"
    return "" if n.get("text") == n.get("hint") else n.get("text")


def quote(s):
    return "'" + s.replace("'", "'\\''") + "'"


full = "".join(chr(i) for i in range(32, 127))
cases_text = {
    "words": "hello world", "quotes": "a\"b'c $(id) `x` ;&| > <", "spaces": "  lead and  two trail  ", "dash": "-x --help",
    "percent": "100% 50%% %", "all-95": full,
}
for label, text in cases_text.items():
    clear()
    screen.sh("input text " + quote(text))
    ref = field()
    verdict(f"{label} stock types the text as asked", ref == text)
    for route, via in ROUTES.items():
        clear()
        rc, out, err = adb2(["--json"] + via + ["ui", "type", "--", text])
        env = json.loads(out)
        got = field()
        ok = cmp(f"type-{label}-{route}", ref.encode(), got.encode()) and rc == 0
        verdict(f"{label} [{route}]", ok, f"via={env.get('via')} act_via={env.get('act_via')} {err.decode()[:100]}")

say("# where one stock `input text` call does not type the text as asked: adb2 against the request")
for label, text in [("percent-s", "a%sb %%s %s%s"), ("long-500", ("abcdefghij" * 50))]:
    clear()
    screen.sh("input text " + quote(text), timeout=200)
    stock_got = field()
    say(f"  info  {label}: one stock call typed {len(stock_got)} of {len(text)} chars, equal to the request: {stock_got == text}")
    for route, via in ROUTES.items():
        clear()
        rc, out, err = adb2(["--json", "--timeout", "120000"] + via + ["ui", "type", text])
        got = field()
        verdict(f"{label} [{route}]", cmp(f"type-{label}-{route}", text.encode(), got.encode()) and rc == 0, f"typed {len(got)}")

clear()
release()
screen.sh("am force-stop com.android.settings")
# only the helper dir of this run's own secret (`ui_helper::device_dir`): the device may be shared
secret = os.path.join(os.environ["ADB2_STATE_DIR"], "secret")
if os.path.exists(secret):
    own = "/data/local/tmp/adb2-ui-" + hashlib.sha256(open(secret, "rb").read()).hexdigest()[:8]
    screen.sh(f"rm -rf {own}")
shutil.rmtree(os.environ["ADB2_STATE_DIR"], ignore_errors=True)
say(f"CASES={cases} DIFFS={diffs}")
sys.exit(1 if diffs else 0)
