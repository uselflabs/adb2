#!/usr/bin/env python3 -I
"""JSON-mode byte-fidelity: decode the envelope's stdout/stdout_b64/stderr and compare with what stock adb emits for
the same command (bytes), plus the output cap. Usage: jsonextra.py ADB2 OUTDIR   (port 5153, emulator-5572, empty 5155)"""
import base64, json, os, subprocess, sys
A, OUT = sys.argv[1], sys.argv[2]; S = "emulator-5572"; P = "5153"; E = "5155"
os.makedirs(OUT, exist_ok=True)
base = {k: v for k, v in os.environ.items() if k not in ("ADB_SERVER_SOCKET","ANDROID_SERIAL","ANDROID_ADB_SERVER_ADDRESS","ADB2_JSON","ADB2_MAX_OUTPUT_BYTES")}
base.update(ANDROID_ADB_SERVER_PORT=P, ADB_USB="0", ADB_MDNS="0")
def run(b, argv, env=None, inp=b""):
    return subprocess.run([b] + argv, env=env or base, input=inp, capture_output=True, timeout=120)
def field(o, k):
    if k in o: return o[k].encode()
    if k + "_b64" in o: return base64.b64decode(o[k + "_b64"])
    return b""
rows = []; bad = 0
def rec(name, ok, note):
    global bad
    rows.append(("OK" if ok else "FAIL", name, note)); print("\t".join(rows[-1]))
    if not ok: bad += 1
def case(name, argv, shell=True, stderr_too=True):
    """exec-out/shell: compare decoded envelope with stock raw stdout bytes."""
    j = run(A, ["--json", "-s", S] + argv); st = run("adb", ["-s", S] + argv)
    try: o = json.loads(j.stdout)
    except Exception as ex: rec(name, False, f"not json: {j.stdout[:80]!r}"); return
    out_ok = field(o, "stdout") == st.stdout
    err_ok = (not shell) or field(o, "stderr") == st.stderr
    rc_ok = (not shell) or o.get("exit_code") == st.returncode
    rec(name, out_ok and err_ok and rc_ok, f"stdout={out_ok}({len(st.stdout)}B) stderr={err_ok} exit_code={o.get('exit_code')}/{st.returncode} status={o.get('status')} b64={'stdout_b64' in o}")
for n, c in [
  ("bin-crlf-nul-ff", "printf 'a\\r\\n\\000\\377\\376b\\r'"),
  ("invalid-utf8-lone", "printf '\\200'"),
  ("utf8-multibyte", "printf '\\303\\274\\346\\227\\245\\360\\237\\231\\202'"),
  ("utf8-truncated-seq", "printf '\\360\\237'"),
  ("controls", "printf '\\001\\002\\033[0m\\t\\b\\f\"\\\\/'"),
  ("empty", "true"),
  ("exit7-both", "echo o; echo e >&2; exit 7"),
  ("exit255", "exit 255"),
  ("exit130", "kill -2 $$"),
  ("crlf-heavy", "i=0; while [ $i -lt 2000 ]; do printf '\\r\\n'; i=$((i+1)); done"),
  ("1MiB+1", "head -c 1048577 /dev/zero | tr '\\0' x"),
  ("3MiB-bin", "head -c 3145728 /dev/zero | tr '\\0' '\\377'"),
]:
    case("shell-" + n, ["shell", c]); case("exec-" + n, ["exec-out", c], shell=False)
# cap: small cap -> output_limit 14, truncated, no output
e = dict(base, ADB2_MAX_OUTPUT_BYTES="1000")
for nm, argv in [("cap-shell", ["shell", "head -c 3000 /dev/zero | tr '\\0' x"]), ("cap-exec", ["exec-out", "head -c 3000 /dev/zero | tr '\\0' x"]), ("cap-ctl-bytes", ["exec-out", "head -c 200 /dev/zero"]), ("cap-under", ["shell", "echo hi"])]:
    p = run(A, ["--json", "-s", S] + argv, env=e); o = json.loads(p.stdout)
    exp_hit = nm != "cap-under"
    ok = (o.get("status") == 14 and o.get("error", {}).get("kind") == "output_limit" and o.get("truncated") is True and not field(o, "stdout") and p.returncode == 14) if exp_hit else (o.get("status") == 0)
    rec(nm, ok, f"status={o.get('status')} kind={o.get('error',{}).get('kind')} truncated={o.get('truncated')} outlen={len(field(o,'stdout'))}")
# passthrough envelope = stock's bytes
for nm, argv in [("pt-get-state", ["get-state"]), ("pt-version", ["version"]), ("pt-get-serialno", ["get-serialno"]), ("pt-forward-list", ["forward", "--list"]), ("pt-bad-cmd", ["frobnicate"]), ("pt-install-missing", ["install", "/nonexistent.apk"])]:
    j = run(A, ["--json", "-s", S] + argv); st = run("adb", ["-s", S] + argv); o = json.loads(j.stdout)
    ok = field(o, "stdout") == st.stdout and field(o, "stderr") == st.stderr and o.get("exit_code") == st.returncode and o.get("via") == "stock-adb"
    rec(nm, ok, f"stdout={field(o,'stdout')==st.stdout} stderr={field(o,'stderr')==st.stderr} exit_code={o.get('exit_code')}/{st.returncode} status={o.get('status')}")
# devices: parsed list vs `adb devices -l`
j = run(A, ["--json", "devices", "-l"]); st = run("adb", ["devices", "-l"]); o = json.loads(j.stdout)
ok = b"List of devices attached\n" + field(o, "raw") + b"\n" == st.stdout and [d["serial"] for d in o["devices"]] == [l.split()[0] for l in st.stdout.decode().splitlines()[1:] if l.strip()]
rec("devices-l-raw", ok, f"n={len(o['devices'])} via={o.get('via')}")
j = run(A, ["--json", "devices"]); st = run("adb", ["devices"]); o = json.loads(j.stdout)
rec("devices-raw", b"List of devices attached\n" + field(o, "raw") + b"\n" == st.stdout, f"n={len(o['devices'])}")
# error mapping vs stock text
for nm, argv, env, st_ in [("err-nodevice", ["shell", "true"], dict(base, ANDROID_ADB_SERVER_PORT=E), 10), ("err-badserial", ["-s", "nosuch", "shell", "true"], base, 10), ("err-multi", ["shell", "true"], base, 11)]:
    j = run(A, ["--json"] + argv, env=env); st = run("adb", argv, env=env); o = json.loads(j.stdout)
    msg = o.get("error", {}).get("message", "")
    ok = o.get("status") == st_ and msg and msg in st.stderr.decode() 
    rec(nm, ok, f"status={o.get('status')}/{st_} msg={msg[:50]!r} stock_rc={st.returncode}")
open(f"{OUT}/summary.tsv", "w").write("\n".join("\t".join(r) for r in rows) + "\n"); print("TOTAL", len(rows), "bad", bad)
