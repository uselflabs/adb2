#!/usr/bin/env python3
"""Probe: does a resident helper holding the UiAutomation slot break stock `uiautomator dump`?
usage: coexist.py <adb> <serial>   (ANDROID_ADB_SERVER_PORT must be set)"""
import subprocess, sys, os, time
adb, s = sys.argv[1], sys.argv[2]
CMD = "CLASSPATH=/data/local/tmp/adb2-ui.jar:/system/framework/uiautomator.jar exec app_process /system/bin Adb2Ui serve 2>/data/local/tmp/adb2-ui.err"
p = subprocess.Popen([adb, "-s", s, "shell", "-T", CMD], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
def req(r):
    p.stdin.write((r+"\n").encode()); p.stdin.flush()
    h = b""
    while not h.endswith(b"\n"):
        c = p.stdout.read(1)
        if not c: return "EOF"
        h += c
    ln, rest = h.decode().split(" ", 1)
    if ln == "-1": return "ERR " + rest
    b = b""
    while len(b) < int(ln): b += p.stdout.read(int(ln) - len(b))
    return f"ok {len(b)} bytes dev {rest.strip()}ms"
print("helper before:", req("dump 0"))
r = subprocess.run([adb, "-s", s, "shell", "uiautomator dump /data/local/tmp/x.xml; echo rc=$?"], capture_output=True, text=True)
print("stock while helper holds:", r.stdout.strip(), r.stderr.strip()[:200])
print("helper after:", req("dump 0"))
print("helper shot after:", req("shot png"))
p.stdin.write(b"quit\n"); p.stdin.close(); p.wait(10)
