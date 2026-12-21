import json, pathlib, sys, datetime as dt, statistics as st
SC = pathlib.Path(sys.argv[1]); 
def hms(s): return s
rw = [l.split()[0] for l in (SC/"rwatch.log").read_text().splitlines() if l.strip()]
ld = []
for l in (SC/"load.log").read_text().splitlines():
    p = l.split(); ld.append((p[0], float(p[2])))
for d in sys.argv[2:]:
    d = pathlib.Path(d); files = sorted(d.glob("*.json"), key=lambda f: f.stat().st_mtime)
    env = (d/"env.txt").read_text(); start0 = dt.datetime.fromtimestamp((d/"env.txt").stat().st_mtime)
    prev = start0; print(f"\n{d}")
    for f in files:
        end = dt.datetime.fromtimestamp(f.stat().st_mtime); a, b = prev.strftime("%H:%M:%S"), end.strftime("%H:%M:%S")
        r = json.loads(f.read_text())["results"][-1]; s = r["summary"]["time_wall_clock"] if "summary" in r else r; mean, sd = s["mean"], s.get("stddev") or 0; r = {"median": s["median"]}
        hits = [t for t in rw if a <= t <= b]; mx = max([v for t, v in ld if a <= t <= b] or [0])
        print(f"  {f.stem:18} {a}-{b} median {r['median']*1000:8.1f} sd/mean {sd/mean:5.1%} maxload1 {mx:5.2f} rustc-1s-hits {len(hits)}")
        prev = end
