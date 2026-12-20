"""Pool hyperfine JSON exports from interleaved rounds: median/p10/p90 wall time per command, ms.
Reads hyperfine 1.x (`times`) and 2.x (`measurements[].time_wall_clock`) exports."""
import json
import statistics
import sys

times = {}
for path in sys.argv[1:]:
    for r in json.load(open(path))["results"]:
        name = r.get("name") or r["command"]
        if "times" in r:
            t = r["times"]
        else:
            t = [m["time_wall_clock"]["value"] for m in r["measurements"]]
        times.setdefault(name, []).extend(t)
print("command\tn\tmedian_ms\tp10_ms\tp90_ms")
for name, t in times.items():
    t = sorted(t)
    n = len(t)
    print(f"{name}\t{n}\t{statistics.median(t) * 1e3:.2f}\t{t[n // 10] * 1e3:.2f}\t{t[n * 9 // 10] * 1e3:.2f}")
