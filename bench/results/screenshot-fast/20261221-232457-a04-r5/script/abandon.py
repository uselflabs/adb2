#!/usr/bin/env python3
"""Abandon-path probe: cold adb2 calls whose agent push is throttled by svcthrottle.py.

usage: abandon.py <out.tsv> <shotdir> <rounds>   env: ADB, ADB2, SERIAL, RELAY_PORT, SERVER_PORT,
ADB2_AGENT_DIR, ADB2_STATE_DIR, AGENT_PATH, AGENT_SIZE.
Per round, gated at load1 < 8: untimed listing + rm of adb2-agent-*; stock shot (direct to the server);
adb2 cold call through the relay; device listing right after and +5 s (agent file and its size,
.part files, head/sh processes); stock shot again. Stock does not go through the relay: a stock
client on a port with no server would start one, and the relay adds well under 1 ms per connection.
"""
import json, os, subprocess, sys, time
out, shots, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
ADB, ADB2, S = os.environ["ADB"], os.environ["ADB2"], os.environ["SERIAL"]
AP, SIZE = os.environ["AGENT_PATH"], os.environ["AGENT_SIZE"]
srv = dict(os.environ, ANDROID_ADB_SERVER_PORT=os.environ["SERVER_PORT"])
rel = dict(os.environ, ANDROID_ADB_SERVER_PORT=os.environ["RELAY_PORT"])
def sh(cmd):
    return subprocess.run([ADB, "-s", S, "shell", cmd], env=srv, capture_output=True, text=True).stdout.strip()
LS = "ls -l /data/local/tmp | grep adb2-agent | awk '{print $5\":\"$NF}' | tr '\\n' ' '; echo \"| procs:\" $(ps -A -o NAME | grep -cE '^head$')"
def timed(argv, env, path):
    with open(path, "wb") as fo:
        t = time.perf_counter(); r = subprocess.run(argv, env=env, stdout=fo, stderr=subprocess.PIPE)
        return (time.perf_counter() - t) * 1e3, r.returncode
f = open(out, "a")
if f.tell() == 0:
    f.write("round\tload1\tstock_ms\tadb2_ms\tstock_again_ms\texcess_ms\tadb2_rc\tvia\tagent_installed\tjson_duration_ms\tbefore_rm\tdevice_right_after\tdevice_plus5s\treason\n")
for r in range(n):
    while os.getloadavg()[0] >= 8: time.sleep(5)
    sh("input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; input keyevent KEYCODE_HOME; sleep 2")  # untimed: the phone dozes during load waits
    pre = sh("ls /data/local/tmp | grep adb2-agent | tr '\\n' ' '; rm -f /data/local/tmp/adb2-agent-*")
    l = os.getloadavg()[0]
    s1, _ = timed([ADB, "-s", S, "exec-out", "screencap", "-p"], srv, f"{shots}/ab-{r}-stock.png")
    j = f"{shots}/ab-{r}-adb2.json"
    a, rc = timed([ADB2, "-s", S, "--json", "screenshot", "-o", f"{shots}/ab-{r}-adb2.png"], rel, j)
    right = sh(LS); time.sleep(5); plus5 = sh(LS)
    s2, _ = timed([ADB, "-s", S, "exec-out", "screencap", "-p"], srv, f"{shots}/ab-{r}-stock_again.png")
    try: js = json.loads(open(j).read().strip().splitlines()[-1])
    except Exception as e: js = {"fallback_reason": f"no json {e}"}
    f.write(f"{r}\t{l:.2f}\t{s1:.1f}\t{a:.1f}\t{s2:.1f}\t{a - (s1 + s2) / 2:.1f}\t{rc}\t{js.get('via','')}\t{js.get('agent_installed','')}\t{js.get('duration_ms','')}\t{pre}\t{right}\t{plus5}\t{js.get('fallback_reason','')}\n")
    f.flush()
print("abandon probe done")
