"""Fresh release process per call: `adb2 ui dump` against a stub server that refuses, which returns
right after open() has (or has not) hashed the jar. Marks off."""
import os, random, statistics, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
stub = subprocess.Popen([sys.executable, "-I", "-c", open(here + "/stub.py").read().replace("5130", "5139")])
time.sleep(0.5)
assert stub.poll() is None, "stub did not start"
env = {k: v for k, v in os.environ.items() if not k.startswith(("ADB", "ANDROID_"))}
env.update(ANDROID_ADB_SERVER_PORT="5139", ADB_USB="0", ADB_MDNS="0", ADB2_STATE_DIR=here + "/state")
def one(b):
    t = time.perf_counter_ns()
    p = subprocess.run([here + "/" + b, "-s", "stub-serial", "--json", "--via", "agent", "ui", "dump"], env=env, capture_output=True, timeout=20)
    ms = (time.perf_counter_ns() - t) / 1e6
    assert b"stub" in p.stdout, p.stdout[:200]  # our stub answered, no other server
    return ms
try:
    names = ["before", "after", "old"]
    res = {n: [] for n in names}
    for i in range(20):
        for n in names: one(n)
    rounds = []
    for i in range(600):
        order = names[:]
        random.shuffle(order)
        r = {n: one(n) for n in order}
        for n in names: res[n].append(r[n])
        rounds.append(r)
    for n in names:
        q = statistics.quantiles(res[n])
        print(f"{n}: median {q[1]:.3f} ms (p25 {q[0]:.3f}, p75 {q[2]:.3f}), n={len(res[n])}")
    for a, b in (("before", "after"), ("after", "old")):
        d = [r[a] - r[b] for r in rounds]
        print(f"paired {a} - {b}: median {statistics.median(d):+.3f} ms")
finally:
    stub.kill()
