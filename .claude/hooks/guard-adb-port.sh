#!/bin/bash
# PreToolUse hook: every adb / adb2 call must name a private server port (CLAUDE.md, Shared-machine
# safety). A bare `adb devices` autostarts a stock server on the shared 5037 (seen 2026-12-21, #147).
# Blocks (exit 2) an adb/adb2 command in command position unless the port is 5130-5199: set inline
# (`ANDROID_ADB_SERVER_PORT=51xx adb ...`), exported earlier in the same command, given as a global
# option `-P 51xx` / `-P51xx`, or already in this hook's environment. A port taken from a variable
# (`=$p`) cannot be checked here and passes. `-L ...:5037` and `ADB_SERVER_SOCKET=...:5037` block.
# Commands that never touch a server (`version`, `help`, `--adb2-version`) pass.
# A sourced file (`source F` / `. F`) is read for the port; unreadable counts as unknown and passes.
# Unbalanced quotes pass (bash refuses them too). Best effort, known gaps: `bash -c "..."`, `$(...)` inside double quotes, a call through a variable
# ($ADB) or inside a script. Fails open (exit != 2) if python3 is missing or the input is malformed.
# Test: tools/test-adb-port-hook.sh.
exec python3 -I -c '
import json, os, re, shlex, sys

cmd = json.load(sys.stdin).get("tool_input", {}).get("command") or ""
LO, HI = 5130, 5199
NO_SERVER = {"version", "--version", "help", "--help", "--adb2-version"}
# words that put the next word in command position
KEYWORDS = {"do", "then", "else", "elif", "if", "while", "until", "!", "{", "time", "exec",
            "command", "sudo", "nohup", "builtin"}
# prefix commands that take flags; the value of these flags is a separate word
PREFIX_FLAGS = {"env": {"-u", "-C", "-S"}, "nice": {"-n"}, "timeout": {"-s", "-k"},
                "xargs": {"-n", "-I", "-L", "-P", "-d", "-E", "-s"}, "watch": {"-n", "-d"}}
SEP = ";&|()`\n"

def ok_port(v):
    return v.startswith("$") or (v.isdigit() and LO <= int(v) <= HI)

def strip_comments_and_heredocs(text):
    # drop unquoted # comments (a # that starts a word) and heredoc bodies: both are data
    out, i, q, n = [], 0, None, len(text)
    while i < n:
        c = text[i]
        if q:
            out.append(c)
            if c == "\\" and q == "\"" and i + 1 < n:
                out.append(text[i + 1]); i += 1
            elif c == q:
                q = None
        elif c in "\"\x27":
            q = c; out.append(c)
        elif c == "\\" and i + 1 < n:
            out.append(c); out.append(text[i + 1]); i += 1
        elif c == "#" and (i == 0 or text[i - 1] in " \t\n;&|("):
            while i < n and text[i] != "\n":
                i += 1
            continue
        else:
            out.append(c)
        i += 1
    lines, kept, i = "".join(out).split("\n"), [], 0
    while i < len(lines):
        kept.append(lines[i])
        m = re.search(r"<<-?\s*([\"\x27]?)([A-Za-z_][A-Za-z0-9_]*)\1", lines[i])
        i += 1
        if m:
            while i < len(lines) and lines[i].strip() != m.group(2):
                i += 1
            i += 1
    return "\n".join(kept)

def segments(text):
    lex = shlex.shlex(text, posix=True, punctuation_chars=SEP)
    lex.whitespace, lex.whitespace_split, lex.commenters = " \t\r", True, ""
    seg = []
    try:
        for tok in lex:
            if tok and set(tok) <= set(SEP):
                yield seg
                seg = []
            else:
                seg.append(tok[:-1] if tok.endswith("$") and tok != "$" else tok)
    except ValueError:  # unbalanced quotes: bash would refuse it too, so nothing runs
        return
    yield seg

def bad_socket(v):
    return v is not None and v.rstrip("/").endswith(":5037")

exported = os.environ.get("ANDROID_ADB_SERVER_PORT")
exported_sock = os.environ.get("ADB_SERVER_SOCKET")
problem = None
for words in segments(strip_comments_and_heredocs(cmd)):
    port, sock, i = None, None, 0
    while i < len(words):
        w = words[i]
        m = re.fullmatch(r"([A-Za-z_][A-Za-z0-9_]*)=(.*)", w)
        if m:
            if m.group(1) == "ANDROID_ADB_SERVER_PORT":
                port = m.group(2)
            elif m.group(1) == "ADB_SERVER_SOCKET":
                sock = m.group(2)
            i += 1
        elif w in ("export", "declare", "local", "readonly"):
            i += 1
            while i < len(words) and re.fullmatch(r"-?[A-Za-z_][A-Za-z0-9_]*(=.*)?", words[i]):
                m = re.fullmatch(r"ANDROID_ADB_SERVER_PORT=(.*)", words[i])
                if m:
                    exported = m.group(1)
                m = re.fullmatch(r"ADB_SERVER_SOCKET=(.*)", words[i])
                if m:
                    exported_sock = m.group(1)
                i += 1
        elif w in ("source", ".") and i + 1 < len(words):
            # a sourced env file usually sets the port: read it; unreadable means unknown, so allowed
            try:
                body = open(os.path.expanduser(words[i + 1])).read()
                for m in re.finditer(r"ANDROID_ADB_SERVER_PORT=[\"\x27]?([^\s\"\x27;]+)", body):
                    exported = m.group(1)
                for m in re.finditer(r"ADB_SERVER_SOCKET=[\"\x27]?([^\s\"\x27;]+)", body):
                    exported_sock = m.group(1)
            except OSError:
                exported = "$sourced"
            i = len(words)
        elif w in KEYWORDS:
            i += 1
        elif w in PREFIX_FLAGS:
            takes = PREFIX_FLAGS[w]
            i += 1
            while i < len(words) and words[i].startswith("-"):
                i += 2 if words[i] in takes else 1
            if w == "timeout" and i < len(words):
                i += 1  # the duration
        else:
            break
    if i >= len(words) or os.path.basename(words[i]) not in ("adb", "adb2"):
        continue
    # global options come before the subcommand (client/commandline.cpp, adb_commandline)
    args, j, first = words[i + 1:], 0, None
    while j < len(args):
        a = args[j]
        if a == "-P" and j + 1 < len(args):
            port = args[j + 1]; j += 2
        elif a.startswith("-P") and len(a) > 2:
            port = a[2:]; j += 1
        elif a == "-L" and j + 1 < len(args):
            sock = args[j + 1]; j += 2
        elif a in ("-s", "-t", "-H", "--one-device") and j + 1 < len(args):
            j += 2
        elif a.startswith("-") and a not in NO_SERVER:
            j += 1
        else:
            first = a
            break
    eff_sock = sock if sock is not None else exported_sock
    if bad_socket(eff_sock):
        problem = (" ".join(words), "a server socket on 5037")
        break
    if eff_sock:  # the server is named by a socket that is not 5037
        continue
    if port is None and first in NO_SERVER:
        continue
    eff = port if port is not None else exported
    if eff is None or not ok_port(eff):
        why = "no ANDROID_ADB_SERVER_PORT / -P" if eff is None else f"port {eff} is outside {LO}-{HI}"
        problem = (" ".join(words), why)
        break

if problem:
    seg, why = problem
    sys.stderr.write(
        f"BLOCKED: `{seg}`: {why}. The adb server on 5037 is shared (CLAUDE.md). "
        f"Prefix the call with ANDROID_ADB_SERVER_PORT=<your assigned port, {LO}-{HI}> or pass -P <port>.\n")
    sys.exit(2)
sys.exit(0)
'
