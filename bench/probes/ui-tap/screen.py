"""Shared by diff.py and run.sh: the Private DNS dialog of an emulator's Settings, used as a target
that changes visibly on every tap (radio buttons) and holds a no-suggestions text field
(inputType 0x2200b1). Everything here goes through stock adb. Needs ADB and SERIAL in the env.

  python3 -I screen.py open            open the dialog
  python3 -I screen.py reset-tap       select "Off" (untimed reset before a timed tap on "Automatic")
  python3 -I screen.py checked         print the text of the checked radio button
"""
import os
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

ADB = os.environ.get("ADB", "adb")
SERIAL = os.environ["SERIAL"]
FILE = "/data/local/tmp/adb2-ui-tap-probe.xml"
PKG = "com.android.settings:id/"
OFF, AUTO, HOST = PKG + "private_dns_mode_off", PKG + "private_dns_mode_opportunistic", PKG + "private_dns_mode_provider"
FIELD = PKG + "private_dns_mode_provider_hostname"


def sh(script, timeout=120):
    return subprocess.run([ADB, "-s", SERIAL, "shell", script], capture_output=True, timeout=timeout,
                          stdin=subprocess.DEVNULL)


def dump():
    for _ in range(3):
        x = sh(f"rm -f {FILE}; uiautomator dump {FILE} >/dev/null; cat {FILE}; rm -f {FILE}").stdout
        if x.startswith(b"<?xml"):
            return ET.fromstring(x)
        time.sleep(1)
    raise SystemExit("stock dump failed")


def nodes(tree):
    return list(tree.iter("node"))


def find(tree, **attrs):
    return [n for n in nodes(tree) if all(n.get(k.replace("_", "-")) == v for k, v in attrs.items())]


def center(n):
    l, t, r, b = (int(v) for v in n.get("bounds").replace("][", ",").strip("[]").split(","))
    return (l + r) // 2, (t + b) // 2


def tap(n):
    sh("input tap %d %d" % center(n))
    time.sleep(0.7)


def open_dialog():
    sh("am force-stop com.android.settings; am start -W -a android.settings.WIRELESS_SETTINGS >/dev/null")
    time.sleep(2)
    for _ in range(3):
        t = dump()
        if find(t, resource_id=OFF):
            return
        row = find(t, text="Private DNS")
        if row:
            tap(row[0])
            time.sleep(1)
        else:
            sh("input swipe 500 1800 500 600")
            time.sleep(1)
    raise SystemExit("could not open the Private DNS dialog")


def checked():
    return [n.get("text") for n in nodes(dump()) if n.get("checked") == "true"]


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "open":
        open_dialog()
    elif cmd == "reset-tap":
        tap(find(dump(), resource_id=OFF)[0])
    elif cmd == "checked":
        print(",".join(checked()))
