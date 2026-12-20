"""Framework-command probe: stock `adb shell <cmd>` vs raw server-protocol routes
for pm / settings / am / input / wm / dumpsys.

Routes:
  stock      `adb -s S shell <cmd>` (new client process per call: today's baseline)
  shell,v2   raw `shell,v2,raw:<cmd>` from a resident client (what adb2 native does)
  abb_exec   raw `abb_exec:<svc>\\0<args>` (adbd's resident abb process runs the
             binder shell command in-process: no sh, no `cmd` fork). stdout only.
  abb        raw `abb:<svc>\\0<args>`: same, but shell-protocol framed, so stdout,
             stderr and exit code are separate (what plain-mode parity needs).
Every route is verified against stock before timing: stdout, stderr and exit code
must be identical (sorted for package lists), and for mutating commands the
device-side effect is read back through stock adb. Timing is interleaved per round.
Usage: python3 -I framework_probe.py SERIAL PORT ROUNDS OUT_DIR"""
import json, os, socket, statistics, struct, subprocess, sys, time
SERIAL, PORT, ROUNDS, OUT = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
ENV = dict(os.environ, ANDROID_ADB_SERVER_PORT=str(PORT))

def req(s, q):
    b = q.encode(); s.sendall(b"%04x" % len(b) + b)
    if s.recv(4, socket.MSG_WAITALL) != b"OKAY":
        n = int(s.recv(4, socket.MSG_WAITALL), 16); raise RuntimeError(s.recv(n).decode())
def open_svc(svc):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=60); s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    req(s, f"host:tport:serial:{SERIAL}"); s.recv(8, socket.MSG_WAITALL); req(s, svc); return s
def read_all(s):
    out = bytearray()
    while (c := s.recv(65536)): out += c
    s.close(); return bytes(out)
def demux(buf):  # shell_protocol.h: [u8 id][u32 LE len][data]; 1 stdout, 2 stderr, 3 exit
    o, e, code, i = bytearray(), bytearray(), None, 0
    while i + 5 <= len(buf):
        pid, ln = buf[i], struct.unpack_from("<I", buf, i + 1)[0]; d = buf[i+5:i+5+ln]; i += 5 + ln
        if pid == 1: o += d
        elif pid == 2: e += d
        elif pid == 3: code = d[0]
    return bytes(o), bytes(e), code
def shell_v2(cmd): return demux(read_all(open_svc(f"shell,v2,raw:{cmd}")))
def abb_exec(args): return read_all(open_svc("abb_exec:" + "\0".join(args))), None, None  # stdout only
def abb(args): return demux(read_all(open_svc("abb:" + "\0".join(args))))
def stock(cmd):
    p = subprocess.run(["adb", "-s", SERIAL, "shell", cmd], capture_output=True, env=ENV, timeout=60)
    return p.stdout, p.stderr, p.returncode

SET = "com.android.settings/.Settings"
CAM = ("com.android.camera2", "android.permission.CAMERA")
def poll(pred, secs=15.0):  # effects of am/input land asynchronously; poll instead of sleeping
    end = time.time() + secs
    while True:
        if pred(): return True
        if time.time() > end: return False
        time.sleep(0.2)
def cam_granted(): return b"permission.CAMERA: granted=true" in stock(f"dumpsys package {CAM[0]}")[0]
def focus(): return [l for l in stock("dumpsys window")[0].splitlines() if b"mCurrentFocus" in l]

# name: (shell command, service args for abb, normalize, prep (untimed, before every call), effect check)
CASES = [
  ("pm list packages", "pm list packages", ["package", "list", "packages"], "sort", None, None),
  ("pm path (error: unknown pkg)", "pm path com.adb2.nonexistent", ["package", "path", "com.adb2.nonexistent"], None, None, None),
  ("settings get", "settings get global adb_enabled", ["settings", "get", "global", "adb_enabled"], None, None, None),
  ("settings get (error: bad ns)", "settings get badns x", ["settings", "get", "badns", "x"], None, None, None),
  ("settings put", "settings put global adb2_probe {v}", ["settings", "put", "global", "adb2_probe", "{v}"], None, None,
     lambda v: stock("settings get global adb2_probe")[0].strip() == v.encode()),
  ("pm grant", f"pm grant {CAM[0]} {CAM[1]}", ["package", "grant", *CAM], None,
     lambda: read_all(open_svc("abb_exec:package\0revoke\0" + "\0".join(CAM))), lambda v: poll(cam_granted)),
  ("am start (cold, after force-stop)", f"am start -n {SET}", ["activity", "start", "-n", SET], "amstart",
     lambda: read_all(open_svc("abb_exec:activity\0force-stop\0com.android.settings")),
     lambda v: poll(lambda: any(b"com.android.settings" in l for l in focus()))),
  ("input keyevent HOME (leaves Settings)", "input keyevent 3", ["input", "keyevent", "3"], None,
     lambda: shell_v2(f"am start -W -n {SET}"),
     lambda v: poll(lambda: not any(b"com.android.settings" in l for l in focus()))),
  ("input tap (no-op at 1,1)", "input tap 1 1", ["input", "tap", "1", "1"], None, None, None),
  # Landing check: (393,719) is the "Network & internet" row of a freshly started Settings on the
  # Pixel_10_b AVD (uiautomator bounds [221,665][566,722]); the tap must move focus to a sub-page.
  ("input tap (lands on Settings row)", "input tap 393 719", ["input", "tap", "393", "719"], None,
     lambda: (read_all(open_svc("abb_exec:activity\0force-stop\0com.android.settings")),
              shell_v2(f"am start -W -n {SET}"),
              poll(lambda: any(l.rstrip().endswith(b".Settings}") for l in focus())), time.sleep(1.5)),  # rows laid out
     lambda v: poll(lambda: any(b"com.android.settings/" in l and not l.rstrip().endswith(b".Settings}") for l in focus()))),
  ("wm size", "wm size", ["window", "size"], None, None, None),
  ("dumpsys battery", "dumpsys battery", None, None, None, None),
]
def norm(r, how):
    o, e, c = r
    if how == "sort": o = b"".join(sorted(o.splitlines(True)))
    if how == "amstart": o = b"\n".join(l for l in o.splitlines() if l.startswith(b"Starting"))
    return o, e, c

os.makedirs(OUT, exist_ok=True)
verify, routes, k = [], [], [0]
def uniq(): k[0] += 1; return f"v{os.getpid()}_{k[0]}"
for name, cmd, args, how, prep, effect in CASES:
    mk = {
      "stock adb shell": lambda v, cmd=cmd: stock(cmd.format(v=v)),
      "shell,v2 (resident client)": lambda v, cmd=cmd: shell_v2(cmd.format(v=v)),
      "exec:": lambda v, cmd=cmd: (read_all(open_svc("exec:" + cmd.format(v=v))), None, None),
    }
    if args:
        mk["shell,v2:cmd <svc> (skips the sh wrapper script)"] = lambda v, args=args: shell_v2("cmd " + " ".join(a.format(v=v) for a in args))
        mk["abb_exec"] = lambda v, args=args: abb_exec([a.format(v=v) for a in args])
        mk["abb"] = lambda v, args=args: abb([a.format(v=v) for a in args])
    if prep: prep()
    v = uniq(); want = norm(stock(cmd.format(v=v)), how)
    want_eff = effect(v) if effect else None
    for rname, fn in mk.items():
        if prep: prep()
        v = uniq(); got = norm(fn(v), how)
        # routes that cannot carry stderr/exit (exec:, abb_exec) are compared on stdout only
        # abb: always reports exit 1 (daemon/shell_service.cpp WaitForExit: `int exit_code = 1;`, never
        # updated for in-process commands), so abb is compared on stdout+stderr and its exit recorded.
        fields = ("stdout",) if got[2] is None else ("stdout", "stderr") if rname == "abb" else ("stdout", "stderr", "exit")
        same = all(g == w for g, w, f in zip(got, want, ("stdout", "stderr", "exit")) if f in fields)
        eff = effect(v) if effect else None
        ok = same and (eff is True if effect else True)
        verify.append({"case": name, "route": rname, "compared": list(fields), "same_as_stock": same,
                       "exit_got": got[2], "exit_stock": want[2],
                       "effect_verified": eff, "ok": ok})
        if not ok: print(f"VERIFY FAIL {name} / {rname}: got={got!r:.160} want={want!r:.160} eff={eff}", file=sys.stderr)
        if ok and (rname != "exec:" or not args): routes.append((name, rname, fn, prep))

times = {(c, r): [] for c, r, _, _ in routes}; failures = []
for rnd in range(ROUNDS):
    print(f"round {rnd + 1}/{ROUNDS} load={os.getloadavg()[0]:.2f}", file=sys.stderr, flush=True)
    for c, r, fn, prep in routes:
        if prep: prep()
        v = uniq(); t = time.perf_counter()
        try: fn(v)
        except (TimeoutError, subprocess.TimeoutExpired) as e:  # recorded, never silently dropped
            failures.append({"case": c, "route": r, "error": repr(e)}); print("TIMEOUT", c, r, file=sys.stderr); continue
        times[(c, r)].append((time.perf_counter() - t) * 1000)
res = [{"case": c, "route": r, "median_ms": round(statistics.median(ts), 2), "min_ms": round(min(ts), 2),
        "mean_ms": round(statistics.mean(ts), 2), "stdev_ms": round(statistics.stdev(ts), 2) if len(ts) > 1 else 0, "n": len(ts)}
       for (c, r), ts in times.items()]
json.dump({"verify": verify, "results": res, "timeouts": failures}, open(f"{OUT}/framework.json", "w"), indent=1)
base, v2 = {}, {}
print("| case | route | median ms | min | mean ± sd | vs stock | vs shell,v2 |\n|---|---|---:|---:|---:|---:|---:|")
for x in res:
    if x["route"] == "stock adb shell": base[x["case"]] = x["median_ms"]
    if x["route"] == "shell,v2 (resident client)": v2[x["case"]] = x["median_ms"]
for x in res:
    b, s = base.get(x["case"]), v2.get(x["case"])
    print(f"| {x['case']} | {x['route']} | {x['median_ms']} | {x['min_ms']} | {x['mean_ms']} ± {x['stdev_ms']} | "
          f"{b/x['median_ms']:.2f}× | {(s/x['median_ms']) if s else float('nan'):.2f}× |")
print("verify:", sum(v["ok"] for v in verify), "/", len(verify), "ok")
