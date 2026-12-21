#!/bin/bash
# PreToolUse hook: every adb / adb2 call must name a private server port (CLAUDE.md, Shared-machine
# safety). A bare `adb devices` autostarts a stock server on the shared 5037 (seen 2026-12-21, #147).
# Blocks (exit 2) an adb/adb2 command in command position unless the port is 5130-5199, set inline
# (`ANDROID_ADB_SERVER_PORT=51xx adb ...`), exported earlier in the same command, given with `-P 51xx`,
# or already in this hook's environment. Commands that never touch a server (`version`, `help`,
# `--adb2-version`) pass. Best effort: a call through a variable ($ADB) or a script is not seen;
# scripts such as bench/run.sh set the port themselves. Test: tools/test-adb-port-hook.sh.
exec python3 -I -c '
import json, os, re, shlex, sys

cmd = json.load(sys.stdin).get("tool_input", {}).get("command") or ""
LO, HI = 5130, 5199
NO_SERVER = {"version", "--version", "help", "--help", "--adb2-version"}
PREFIX = {"env", "exec", "time", "nice", "command", "sudo", "nohup"}

def ok_port(v):
    return v.isdigit() and LO <= int(v) <= HI

exported = os.environ.get("ANDROID_ADB_SERVER_PORT")
problems = []

# heredoc bodies are data, not commands: drop them before tokenizing
def strip_heredocs(text):
    out, lines, i = [], text.split("\n"), 0
    while i < len(lines):
        out.append(lines[i])
        m = re.search(r"<<-?\s*([\"\x27]?)([A-Za-z_][A-Za-z0-9_]*)\1", lines[i])
        i += 1
        if m:
            while i < len(lines) and lines[i].strip() != m.group(2):
                i += 1
            i += 1  # the terminator line
    return "\n".join(out)

def segments(text):
    # quote-aware tokens; an unquoted newline, ; & | ( ) or backtick starts a new command
    lex = shlex.shlex(text, posix=True, punctuation_chars=";&|()`\n")
    lex.whitespace = " \t\r"
    lex.whitespace_split = True
    seg = []
    try:
        for tok in lex:
            if tok and set(tok) <= set(";&|()`\n"):
                yield seg, " ".join(seg)
                seg = []
            else:
                seg.append(tok[:-1] if tok.endswith("$") and tok != "$" else tok)
    except ValueError:  # unbalanced quotes: fall back to a plain split
        for part in re.split(r"[;&|()`\n]", text):
            yield part.split(), part
        return
    yield seg, " ".join(seg)

for words, seg in segments(strip_heredocs(cmd)):
    port = None
    i = 0
    while i < len(words):
        w = words[i]
        m = re.fullmatch(r"([A-Za-z_][A-Za-z0-9_]*)=(.*)", w)
        if m:
            if m.group(1) == "ANDROID_ADB_SERVER_PORT":
                port = m.group(2)
            i += 1
        elif w == "export" and i + 1 < len(words):
            m = re.fullmatch(r"ANDROID_ADB_SERVER_PORT=(.*)", words[i + 1])
            if m:
                exported = m.group(1)
            i += 2
        elif w in PREFIX:
            i += 1
        elif w == "timeout":
            i += 2  # timeout DURATION
        else:
            break
    if i >= len(words) or os.path.basename(words[i]) not in ("adb", "adb2"):
        continue
    args = words[i + 1:]
    if "-P" in args and args.index("-P") + 1 < len(args):
        port = args[args.index("-P") + 1]
    first = next((a for a in args if not a.startswith("-") or a in NO_SERVER), None)
    if port is None and first in NO_SERVER:
        continue
    eff = port if port is not None else exported
    if eff is None or not ok_port(eff):
        problems.append((seg.strip(), eff))
        break

if problems:
    seg, eff = problems[0]
    why = "no ANDROID_ADB_SERVER_PORT / -P" if eff is None else f"port {eff} is outside {LO}-{HI}"
    sys.stderr.write(
        f"BLOCKED: `{seg}`: {why}. The adb server on 5037 is shared (CLAUDE.md). "
        f"Prefix the call with ANDROID_ADB_SERVER_PORT=<your assigned port, {LO}-{HI}> or pass -P <port>.\n")
    sys.exit(2)
sys.exit(0)
'
