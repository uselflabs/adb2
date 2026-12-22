#!/usr/bin/env python3
"""Probe what `input text` puts into a field, through stock adb, per string (#37 PR 1).

Needs a focused, empty-able EditText that the IME does not autocorrect. Used on an API 37 emulator:
Settings > Network & internet > Private DNS > "Private DNS provider hostname"
(inputType 0x2200b1, textFilter variation). The field is read back with `uiautomator dump`.
Env: ANDROID_ADB_SERVER_PORT, ADB_USB=0, SERIAL. Writes JSON to the path in argv[1].
"""
import json
import os
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

SERIAL = os.environ["SERIAL"]
FIELD = "com.android.settings:id/private_dns_mode_provider_hostname"


def sh(script, timeout=300):
    r = subprocess.run(["adb", "-s", SERIAL, "shell", script], capture_output=True, timeout=timeout)
    return r.returncode, r.stdout, r.stderr


def quote(s):
    return "'" + s.replace("'", "'\\''") + "'"


def read():
    rc, out, err = sh("uiautomator dump /data/local/tmp/probe37.xml >/dev/null; cat /data/local/tmp/probe37.xml")
    for n in ET.fromstring(out).iter("node"):
        if n.get("resource-id") == FIELD:
            assert n.get("focused") == "true", "field lost focus"
            return "" if n.get("text") == n.get("hint") else n.get("text")
    raise SystemExit("field not on screen")


def clear():
    sh("input keycombination 113 29; input keyevent 67")
    assert read() == "", "could not clear"


def case(script):
    clear()
    rc, out, err = sh(script)
    time.sleep(0.3)
    return {"rc": rc, "stdout": out.decode("utf-8", "replace"), "stderr": err.decode("utf-8", "replace")[:600], "field": read()}


def main():
    res = {"singles": {}, "strings": {}, "split": {}}
    for i in range(32, 127):
        c = chr(i)
        res["singles"][c] = case("input text " + quote(c))
    full = "".join(chr(i) for i in range(32, 127))
    for s in [full, " lead", "trail ", "two  spaces", "  ", "a b c", "-x", "--help", "-d", "%", "%%", "%s", "%%s",
              "a%", "50%", "a%sb", "%s%s", "$(id)", "`id`", "a;b|c&d", "\"q\" 'r'", "\\n", "~/x*?", "Hello World"]:
        res["strings"][s] = case("input text " + quote(s))
    for s, parts in [("%s", ["%", "s"]), ("a%sb", ["a%", "sb"]), ("%%s", ["%%", "s"]), ("%s%s", ["%", "s%", "s"])]:
        res["split"][s] = case(" && ".join("input text " + quote(p) for p in parts))
    sh("rm -f /data/local/tmp/probe37.xml")
    json.dump(res, open(sys.argv[1], "w"), indent=1)
    bad = [c for c, r in res["singles"].items() if r["field"] != c or r["rc"]]
    print("singles not typed as given:", bad)
    for k in ("strings", "split"):
        for s, r in res[k].items():
            print(k, repr(s), "->", repr(r["field"]), r["rc"], (r["stdout"] + r["stderr"])[:80] if r["field"] != s else "")


if __name__ == "__main__":
    main()
