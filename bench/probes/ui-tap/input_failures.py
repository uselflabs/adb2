#!/usr/bin/env python3 -I
"""What `input` returns and prints when it fails, which `ok: true` of `ui tap` / `ui type` depends on
(#37 PR 1). None of these injects anything a focused field keeps, except the two off-screen taps.
Env: ANDROID_ADB_SERVER_PORT, ADB_USB=0, SERIAL (emulator). Writes JSON to argv[1].
"""
import json
import os
import subprocess
import sys

serial = os.environ["SERIAL"]
assert serial.startswith("emulator-")
res = []
for c in ["input tap 1 1000", "input tap a b", "input tap", "input tap 10", "input tap 99999 99999", "input tap -5 -5",
          "input text", "input text ''", "input text '\u00e9'", "input text 'a \u00e9 b'", "input bogus"]:
    r = subprocess.run(["adb", "-s", serial, "shell", c], capture_output=True, timeout=60, stdin=subprocess.DEVNULL)
    res.append({"command": c, "rc": r.returncode, "stdout": r.stdout.decode("utf-8", "replace"),
                "stderr_head": r.stderr.decode("utf-8", "replace").strip().splitlines()[:3]})
    print(c, "->", r.returncode, len(r.stdout), len(r.stderr))
json.dump(res, open(sys.argv[1], "w"), indent=1)
