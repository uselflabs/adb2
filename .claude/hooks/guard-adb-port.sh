#!/bin/bash
# PreToolUse hook, a best-effort backstop (CLAUDE.md, Shared-machine safety; #147).
# The primary guard is .claude/settings.json "env": ANDROID_ADB_SERVER_PORT is a non-numeric
# placeholder, so a bare `adb` / `adb2` call fails instead of autostarting a server on the shared 5037.
# This hook only blocks (exit 2) the explicit ways round that default, when the command text
# both runs adb/adb2 (a word match) AND spells one of: ANDROID_ADB_SERVER_PORT=5037, `-P 5037`,
# `:5037` in an -L / ADB_SERVER_SOCKET value, ANDROID_ADB_SERVER_PORT= (empty),
# `unset ANDROID_ADB_SERVER_PORT`, `env -u ANDROID_ADB_SERVER_PORT`, `env -i` (unless that call sets the port to 5130-5199).
# No shell parsing: false positives are possible only for text that mentions adb and spells one of
# those tokens; anything else (a variable, a script, `bash -c`) is not seen. Fails open: an internal error exits 0, and
# a missing python3 exits 127 (any non-2 exit does not block). A call that must touch 5037 is the user's to run: `! <command>`.
# Test: tools/test-adb-port-hook.sh.
exec python3 -I -c '
import json, re, sys
try:
    cmd = json.load(sys.stdin).get("tool_input", {}).get("command") or ""
    runs_adb = re.search(r"(^|[\s;&|(`])(\S*/)?adb2?(\s|$)", cmd)
    P = "ANDROID_ADB_SERVER_PORT"
    routes = [
        P + r"=[\"\x27]?5037\b",
        r"(^|\s)-P\s*5037\b",
        r"(-L\s*|ADB_SERVER_SOCKET=)[\"\x27]?\S*:5037\b",
        P + r"=([\s;&|)]|$|\"\"|\x27\x27)",
        r"\bunset[ \t]+(([A-Za-z_]\w*|-[a-z]+)[ \t]+)*" + P + r"(?![\w=])",
        r"\benv\s+(\S+\s+)*?-u\s*" + P,
        r"\benv\s+(-\S+\s+)*(-i|--ignore-environment)(\s|$)(?!([A-Za-z_]\w*=\S*\s+)*?" + P + r"=51[3-9]\d\b)",
    ]
    if runs_adb and any(re.search(r, cmd) for r in routes):
        sys.stderr.write("guard-adb-port: blocked, this adb/adb2 call routes to the shared server on 5037. "
                         "Set ANDROID_ADB_SERVER_PORT to your private port 5130-5199. "
                         "If 5037 is really intended, the user runs it with ! <command>.\n")
        sys.exit(2)
except SystemExit:
    raise
except Exception:
    pass
'
