import os, statistics, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
stub = subprocess.Popen([sys.executable, "-I", here + "/stub.py"])
time.sleep(0.5)
env = {k: v for k, v in os.environ.items() if not k.startswith(("ADB", "ANDROID_"))}
env.update(ANDROID_ADB_SERVER_PORT="5130", ADB2_STATE_DIR=here + "/state", ADB2_PHASE_LOG=here + "/phase.log")
def one(b, args):
    try: os.remove(here + "/phase.log")
    except FileNotFoundError: pass
    t = time.perf_counter_ns()
    p = subprocess.run([here + "/" + b] + args, env=env, capture_output=True, timeout=20)
    wall = (time.perf_counter_ns() - t) / 1e6
    marks = [l.split() for l in open(here + "/phase.log").read().splitlines()] if os.path.exists(here + "/phase.log") else []
    st = [int(v) for k, v in marks if k == "jar_hash_start"]; en = [int(v) for k, v in marks if k == "jar_hash_end"]
    return wall, [(b - a) / 1e6 for a, b in zip(st, en)], p
try:
    names = sys.argv[1].split(",")
    dump = ["-s", "stub-serial", "--json", "--via", "agent", "ui", "dump"]
    w, h, p = one(names[0], dump)
    print("probe: rc", p.returncode, "hashes", len(h), p.stdout.decode()[:200])
    res = {n: {"dump": [], "hash": [], "count": set(), "version": []} for n in names}
    for i in range(300):
        for n in (names if i % 2 == 0 else names[::-1]):
            w, h, _ = one(n, dump)
            res[n]["dump"].append(w); res[n]["hash"].append(sum(h)); res[n]["count"].add(len(h))
            res[n]["version"].append(one(n, ["--adb2-version"])[0])
    q = lambda v: "median %.3f ms (p25 %.3f, p75 %.3f)" % (statistics.median(v), statistics.quantiles(v)[0], statistics.quantiles(v)[2])
    for n in names:
        print(n, "hashes per call", res[n]["count"])
        print("  in-process hash time", q(res[n]["hash"]))
        print("  ui dump against the stub, whole process", q(res[n]["dump"]))
        print("  --adb2-version (no hashing)", q(res[n]["version"]))
finally:
    stub.kill()
