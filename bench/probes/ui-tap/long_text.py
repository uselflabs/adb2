#!/usr/bin/env python3
"""How much of a long `input text` arrives, one call against calls of 32 characters (#37 PR 1).

Same field and env as typeable.py. The platform drops key events older than 10 s and one `input text`
call stamps them all at once, so what arrives depends on how fast the device is. Writes JSON to argv[1].
"""
import json
import subprocess
import sys
import time

sys.argv, out = sys.argv[:1], sys.argv[1]
sys.dont_write_bytecode = True
import os  # noqa: E402

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import typeable  # noqa: E402

res = []
for n, chunk in [(100, 0), (500, 0), (1000, 0), (3000, 0), (500, 32), (1000, 32)]:
    text = ("abcdefghij" * 300)[:n]
    typeable.clear()
    script = "input text " + text if not chunk else " && ".join(
        "input text " + text[i:i + chunk] for i in range(0, n, chunk))
    typeable.sh("logcat -c")
    start = time.time()
    rc, stdout, stderr = typeable.sh(script)
    took = time.time() - start
    got = typeable.read()
    stale = typeable.sh("logcat -d | grep -c 'InputDispatcher: Dropped event because it is stale'")[1].decode().strip()
    res.append({"chars": n, "chunk": chunk, "rc": rc, "output_bytes": len(stdout + stderr), "seconds": round(took, 2),
                "typed": len(got), "is_prefix": text.startswith(got), "stale_drop_log_lines": int(stale or 0),
                "host_load1": round(os.getloadavg()[0], 1)})
    print(res[-1], flush=True)
typeable.clear()
typeable.sh("rm -f /data/local/tmp/probe37.xml")
json.dump(res, open(out, "w"), indent=1)
