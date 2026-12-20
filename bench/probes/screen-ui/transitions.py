#!/usr/bin/env python3
"""Probe: is a resident helper's dump still equal to stock after the UI changes under it?

For each transition: start the helper on the current screen and dump once (it is now warm and receiving events),
navigate, wait, dump with idle 0 and idle 1000, quit the helper, take a stock `uiautomator dump`, and `cmp`.
Also checks the cold one-shot helper with no idle wait (`Adb2Ui dump 0`) against stock on the final screen.

usage: transitions.py <adb> <serial> <outdir>   (ANDROID_ADB_SERVER_PORT must be set)
"""
import os
import subprocess
import sys
import time

CP = "CLASSPATH=/data/local/tmp/adb2-ui.jar:/system/framework/uiautomator.jar"
SERVE = CP + " exec app_process /system/bin Adb2Ui serve 2>/dev/null"

TRANSITIONS = [
    ("settings", "am start -W -S -n com.android.settings/.Settings"),
    ("network", "am start -W -a android.settings.WIRELESS_SETTINGS"),
    ("apps", "am start -W -a android.settings.APPLICATION_SETTINGS"),
    ("home", "input keyevent KEYCODE_HOME"),
    # About page: its content keeps emitting accessibility events, so a 1 s idle never comes.
    ("about", "am start -W -a android.settings.DEVICE_INFO_SETTINGS"),
]


def main():
    adb, serial, out = sys.argv[1:4]
    os.makedirs(out, exist_ok=True)

    def sh(cmd):
        return subprocess.run([adb, "-s", serial, "shell", cmd], capture_output=True).stdout

    def stock():
        # uiautomator exits 0 even on "ERROR: could not get idle state.", so remove the file first and
        # check that a new one was written.
        r = sh("rm -f /data/local/tmp/tr.xml; uiautomator dump /data/local/tmp/tr.xml 2>&1 | grep -q ERROR "
               "&& echo STOCK_ERR || cat /data/local/tmp/tr.xml")
        return r if r.startswith(b"<?xml") else b"STOCK_ERR"

    def req(p, r):
        p.stdin.write((r + "\n").encode())
        p.stdin.flush()
        h = b""
        while not h.endswith(b"\n"):
            c = p.stdout.read(1)
            if not c:
                raise SystemExit("helper closed")
            h += c
        ln = int(h.split(b" ")[0])
        if ln < 0:
            return b"ERR " + h.strip()
        b = b""
        while len(b) < ln:
            b += p.stdout.read(ln - len(b))
        return b

    rows = []
    sh(TRANSITIONS[0][1])
    time.sleep(2)
    for name, cmd in TRANSITIONS[1:]:
        p = subprocess.Popen([adb, "-s", serial, "shell", "-T", SERVE], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, bufsize=0)
        req(p, "dump 0")  # warm on the previous screen
        sh(cmd)
        time.sleep(2)
        d0 = req(p, "dump 0")
        d1000 = req(p, "dump 1000")
        p.stdin.write(b"quit\n")
        p.stdin.close()
        p.wait(10)
        s = stock()
        def verdict(d):
            if d.startswith(b"ERR "):
                return "ERR(" + d.decode()[3:60] + ")"
            if s == b"STOCK_ERR":
                return "stock failed; helper returned %d bytes" % len(d)
            return str(d == s)
        rows.append((name, len(s), verdict(d0), verdict(d1000)))
    sh("am start -W -n com.android.settings/.Settings")
    time.sleep(2)
    cold = subprocess.run([adb, "-s", serial, "exec-out", CP + " app_process /system/bin Adb2Ui dump 0 2>/dev/null"],
                          capture_output=True).stdout
    cold = cold.split(b"\n", 1)[1]
    s = stock()
    with open(os.path.join(out, "transitions.tsv"), "w") as f:
        f.write("after_transition_to\tstock_bytes\twarm_dump0_identical\twarm_dump1000_identical\n")
        for r in rows:
            f.write("%s\t%d\t%s\t%s\n" % r)
        f.write("cold_oneshot_dump0_vs_stock\t%d\t%s\t-\n" % (len(s), cold == s))
    print(open(os.path.join(out, "transitions.tsv")).read())


if __name__ == "__main__":
    main()
