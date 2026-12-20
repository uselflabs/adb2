#!/usr/bin/env python3 -I
"""JSON-mode sanity: each invocation must print exactly one JSON object line on stdout (nothing else),
stderr empty, with the documented status (== process rc). Usage: jsonsweep.py ADB2 OUTDIR"""
import json, os, subprocess, sys
A, OUT = sys.argv[1], sys.argv[2]
S = "emulator-5572"; E = "5155"; P = "5153"; SINGLE = "5188"
base = {k: v for k, v in os.environ.items() if k not in ("ADB_SERVER_SOCKET","ANDROID_SERIAL","ANDROID_ADB_SERVER_ADDRESS","ADB2_JSON")}
def env(port=P, **kw):
    e = dict(base); e["ANDROID_ADB_SERVER_PORT"] = port; e.update(kw); return e
NOENV = dict(ADB_USB="0", ADB_LOCAL_TRANSPORT_MAX_PORT="5554", ADB_MDNS="0")
# (name, argv, env, stdin, expected status or set, extra check)
C = [
 ("shell-true", ["--json","-s",S,"shell","true"], env(), None, 0),
 ("shell-echo", ["--json","-s",S,"shell","echo","hi"], env(), None, 0),
 ("shell-exit7", ["--json","-s",S,"shell","exit 7"], env(), None, 20),
 ("shell-exit255", ["--json","-s",S,"shell","exit 255"], env(), None, 20),
 ("shell-kill9", ["--json","-s",S,"shell","kill -9 $$"], env(), None, 20),
 ("shell-stderr", ["--json","-s",S,"shell","echo o; echo e >&2"], env(), None, 0),
 ("shell-binary", ["--json","-s",S,"shell","printf '\\377\\376\\000a\\r\\n'"], env(), None, 0),
 ("shell-unicode", ["--json","-s",S,"shell","echo","ünï 日本語 🙂"], env(), None, 0),
 ("shell-big", ["--json","-s",S,"shell","head -c 3000000 /dev/zero | tr '\\0' a"], env(), None, 0),
 ("shell-stdin", ["--json","-s",S,"shell","cat"], env(), b"piped\n", 0),
 ("shell-echo-json-token", ["--json","-s",S,"shell","echo","--json"], env(), None, 0),
 ("shell-json-last-global", ["-s",S,"--json","shell","echo","x"], env(), None, 0),
 ("shell-json-twice", ["--json","--json","-s",S,"shell","echo","x"], env(), None, 0),
 ("shell-env-json", ["-s",S,"shell","echo","x"], env(ADB2_JSON="1"), None, 0),
 ("shell-env-json-yes", ["-s",S,"shell","echo","x"], env(ADB2_JSON="yes"), None, None),
 ("shell-env0-flag", ["--json","-s",S,"shell","echo","x"], env(ADB2_JSON="0"), None, 0),
 ("shell-after-dd", ["--json","-s",S,"shell","--","-n"], env(), None, {0,20}),
 ("shell-interactive-refused", ["--json","-s",S,"shell"], env(), None, 2),
 ("shell-bad-serial", ["--json","-s","nosuch","shell","true"], env(), None, 10),
 ("shell-no-device", ["--json","shell","true"], env(E), None, 10),
 ("shell-multi", ["--json","shell","true"], env(), None, 11),
 ("shell-unauth", ["--json","-s","unauth-dev","shell","true"], env("5158"), None, 12),
 ("shell-offline", ["--json","-s","offline-dev","shell","true"], env("5158"), None, 13),
 ("shell-connecting", ["--json","-s","connecting-dev","shell","true"], env("5158"), None, 13),
 ("shell-fake-other", ["--json","-s","zzz","shell","true"], env("5158"), None, {10,14}),
 ("shell-server-down", ["--json","-s",S,"shell","true"], env("5160",**NOENV), None, {0,10,14,20}),
 ("shell-bad-port", ["--json","-P","abc","-s",S,"shell","true"], env(), None, {14,20,2,10}),
 ("shell-t-id", ["--json","-t","2","shell","echo","ok"], env(), None, 0),
 ("shell-t-bad", ["--json","-t","99999","shell","true"], env(), None, 10),
 ("shell-e-multi", ["--json","-e","shell","true"], env(), None, 11),
 ("shell-env-serial", ["--json","shell","echo","ok"], env(ANDROID_SERIAL=S), None, 0),
 ("shell-json-serial-literal", ["--json","-s","--json","shell","true"], env(), None, 10),
 ("shell-json-serial-literal-noflag", ["-s","--json","shell","true"], env(), None, None),  # plain: must NOT be JSON
 ("exec-echo", ["--json","-s",S,"exec-out","echo","hi"], env(), None, 0),
 ("exec-binary", ["--json","-s",S,"exec-out","head -c 64 /dev/urandom"], env(), None, 0),
 ("exec-crlf-nul", ["--json","-s",S,"exec-out","printf 'a\\r\\n\\0b'"], env(), None, 0),
 ("exec-empty", ["--json","-s",S,"exec-out","true"], env(), None, 0),
 ("exec-big", ["--json","-s",S,"exec-out","head -c 3000000 /dev/zero"], env(), None, 0),
 ("exec-echo-json-token", ["--json","-s",S,"exec-out","echo","--json"], env(), None, 0),
 ("exec-noargs", ["--json","-s",S,"exec-out"], env(), None, {2,20,14}),
 ("exec-bad-serial", ["--json","-s","nosuch","exec-out","true"], env(), None, 10),
 ("exec-multi", ["--json","exec-out","true"], env(), None, 11),
 ("exec-no-device", ["--json","exec-out","true"], env(E), None, 10),
 ("exec-unauth", ["--json","-s","unauth-dev","exec-out","true"], env("5158"), None, 12),
 ("exec-offline", ["--json","-s","offline-dev","exec-out","true"], env("5158"), None, 13),
 ("devices", ["--json","devices"], env(), None, 0),
 ("devices-l", ["--json","devices","-l"], env(), None, 0),
 ("devices-single", ["--json","devices","-l"], env(SINGLE), None, 0),
 ("devices-empty", ["--json","devices"], env(E), None, 0),
 ("devices-env", ["devices"], env(ADB2_JSON="1"), None, 0),
 ("devices-x", ["--json","devices","-x"], env(), None, {20,2}),
 ("devices-fake", ["--json","devices"], env("5158"), None, {14,20}),
 ("devices-down", ["--json","devices"], env("5160",**NOENV), None, {0,10,14,20}),
 ("devices-H-P", ["--json","-H","127.0.0.1","-P",P,"devices"], env(E), None, 0),
 ("devices-L", ["--json","-L","tcp:"+P,"devices"], env(E), None, 0),
 ("devices-after-flag-json", ["devices","--json"], env(), None, None),  # plain: stock error
 ("version", ["--json","version"], env(), None, 0),
 ("get-state", ["--json","-s",S,"get-state"], env(), None, 0),
 ("get-state-bad", ["--json","-s","nosuch","get-state"], env(), None, 10),
 ("get-serialno", ["--json","-s",S,"get-serialno"], env(), None, 0),
 ("forward-list", ["--json","forward","--list"], env(), None, 0),
 ("logcat-d", ["--json","-s",S,"logcat","-d","-t","3"], env(), None, 0),
 ("logcat-refused", ["--json","-s",S,"logcat"], env(), None, 2),
 ("track-devices-refused", ["--json","track-devices"], env(), None, 2),
 ("wait-for-device-refused", ["--json","-s",S,"wait-for-device"], env(), None, 2),
 ("jdwp-refused", ["--json","-s",S,"jdwp"], env(), None, 2),
 ("server-refused", ["--json","server"], env(), None, 2),
 ("nodaemon-refused", ["--json","nodaemon","server"], env(), None, 2),
 ("fork-server-refused", ["--json","fork-server","server"], env(), None, 2),
 ("no-command", ["--json"], env(), None, {2,20}),
 ("unknown-cmd", ["--json","frobnicate"], env(), None, 20),
 ("unknown-option", ["--json","-Z","shell","true"], env(), None, {2,20}),
 ("install-missing", ["--json","-s",S,"install","/nonexistent.apk"], env(), None, 20),
 ("stale-devices", None, None, None, None),  # filled below
]
os.makedirs(OUT, exist_ok=True)
rows = []; bad = 0
for name, argv, e, stdin, want in C:
    if argv is None: continue
    p = subprocess.run([A] + argv, env=e, input=stdin if stdin is not None else b"", capture_output=True, timeout=120)
    out, err, rc = p.stdout, p.stderr, p.returncode
    open(f"{OUT}/{name}.out", "wb").write(out); open(f"{OUT}/{name}.err", "wb").write(err)
    verdict = "OK"; note = ""
    if want is None:
        try: json.loads(out); verdict = "NOTE"; note = "stdout parsed as JSON in a plain invocation!"; bad += 1
        except Exception: note = "plain (non-JSON) as expected"
    else:
        try:
            lines = out.split(b"\n")
            if not out.endswith(b"\n") or len(lines) != 2: raise ValueError(f"stdout is not exactly one line (lines={len(lines)-1})")
            obj = json.loads(out)
            if not isinstance(obj, dict): raise ValueError("not an object")
            if err: raise ValueError(f"stderr not empty: {err[:80]!r}")
            if obj.get("status") != rc: raise ValueError(f"status {obj.get('status')} != rc {rc}")
            ok = {want} if isinstance(want, int) else want
            if rc not in ok: raise ValueError(f"rc {rc} not in {sorted(ok)}")
            if obj.get("schema") != 1: raise ValueError("schema")
            if obj.get("ok") != (rc == 0): raise ValueError("ok flag")
            note = f"op={obj.get('op')} via={obj.get('via')} kind={obj.get('error',{}).get('kind')}"
        except Exception as ex:
            verdict = "FAIL"; note = f"{ex}: rc={rc} out={out[:200]!r}"; bad += 1
    rows.append((verdict, name, rc, note)); print("\t".join(map(str, rows[-1])))
open(f"{OUT}/summary.tsv", "w").write("\n".join("\t".join(map(str, r)) for r in rows) + "\n")
print("TOTAL", len(rows), "bad", bad)
