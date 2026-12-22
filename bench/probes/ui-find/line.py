#!/usr/bin/env python3 -I
"""One summary line of a hyperfine JSON (any hyperfine version: `summary` or flat) or of
serve_bench.py's flat JSON. Usage: line.py FILE NAME"""
import json, sys

r = json.load(open(sys.argv[1]))["results"][0]
s = r.get("summary", {}).get("time_wall_clock", r)
n = len(r["times"]) if "times" in r else len(r.get("measurements", []))
print("  %-18s median %8.1f ms  min %8.1f  max %8.1f  n=%d" % (sys.argv[2], s["median"] * 1000, s["min"] * 1000, s["max"] * 1000, n))
