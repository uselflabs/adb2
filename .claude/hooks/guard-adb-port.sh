#!/bin/bash
# PreToolUse hook: every adb / adb2 call must name a private server port (CLAUDE.md, Shared-machine
# safety). A bare `adb devices` autostarts a stock server on the shared 5037 (seen 2026-12-21, #147).
# Blocks (exit 2) an adb/adb2 command in command position unless the port is 5130-5199: set inline
# (`ANDROID_ADB_SERVER_PORT=51xx adb ...`), exported earlier in the same command, given as a global
# option `-P 51xx` / `-P51xx`, or already in this hook's environment. A port taken from a variable
# (`=$p`) cannot be checked here and passes. `-L ...:5037` and `ADB_SERVER_SOCKET=...:5037` block.
# Commands that never touch a server (`version`, `help`, `--adb2-version`) pass.
# A sourced file (`source F` / `. F`) is read for exported lines; an unreadable one changes nothing.
# Unparsable quoting falls back to a plain split (fails closed). Best effort, known gaps: `bash -c "..."`, `$(...)` inside double quotes, a call through a variable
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

HEREDOC = re.compile(r"<<-?\s*(?:\\([A-Za-z_][\w-]*)|([\"\x27])([A-Za-z_][\w-]*)\2|([A-Za-z_][\w-]*))")

def strip_heredocs(text):
    # heredoc bodies are data: drop them first, so an apostrophe inside cannot skew quote tracking
    lines, kept, i = text.split("\n"), [], 0
    while i < len(lines):
        line = lines[i]
        kept.append(line)
        i += 1
        for m in HEREDOC.finditer(line):
            if line[max(0, m.start() - 1)] == "<" and m.start() > 0:
                continue  # <<< here-string or $((1<<X))
            word = m.group(1) or m.group(3) or m.group(4)
            while i < len(lines) and lines[i].strip() != word:
                i += 1
            i += 1
    return "\n".join(kept)

def strip_comments(text):
    # drop unquoted # comments (a # that starts a word); handles "..", \x27..\x27, $\x27..\x27 and escapes
    out, i, q, n = [], 0, None, len(text)
    while i < n:
        c = text[i]
        if q:
            out.append(c)
            if c == "\\" and q in ("\"", "$") and i + 1 < n:
                out.append(text[i + 1]); i += 1
            elif c == ("\x27" if q == "$" else q):
                q = None
        elif c == "$" and i + 1 < n and text[i + 1] == "\x27":
            q = "$"; out.append(c); out.append(text[i + 1]); i += 1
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
    return "".join(out)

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
    except ValueError:  # shlex cannot parse it: fall back to a plain split and check every piece
        for part in re.split(r"[;&|()`\n]", text):
            yield part.split()
        return
    yield seg

def bad_socket(v):
    return v is not None and v.rstrip("/").endswith(":5037")

exported = os.environ.get("ANDROID_ADB_SERVER_PORT")
exported_sock = os.environ.get("ADB_SERVER_SOCKET")
problem = None
for words in segments(strip_comments(strip_heredocs(cmd))):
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
        elif w in ("export", "declare", "local", "readonly", "typeset"):
            # only export, or declare/local/readonly/typeset with -x, reaches the environment of adb
            flags = []
            i += 1
            while i < len(words) and words[i].startswith("-"):
                flags.append(words[i]); i += 1
            exports = w == "export" or any("x" in f for f in flags)
            while i < len(words) and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*(=.*)?", words[i]):
                m = re.fullmatch(r"(ANDROID_ADB_SERVER_PORT|ADB_SERVER_SOCKET)=(.*)", words[i])
                if m and exports:
                    if m.group(1) == "ANDROID_ADB_SERVER_PORT":
                        exported = m.group(2)
                    else:
                        exported_sock = m.group(2)
                i += 1
        elif w in ("source", ".") and i + 1 < len(words):
            # a sourced env file may export the port: read it (exported, uncommented lines only).
            # An unreadable path changes nothing, so a later bare adb call still blocks.
            path = os.path.expanduser(os.path.expandvars(words[i + 1]))
            try:
                body = open(path).read() if "$" not in path else ""
            except OSError:
                body = ""
            for line in body.splitlines():
                m = re.match(r"\s*export\s+(?:[A-Za-z_]\w*=\S*\s+)*(ANDROID_ADB_SERVER_PORT|ADB_SERVER_SOCKET)=[\"\x27]?([^\s\"\x27;]+)", line)
                if m:
                    if m.group(1) == "ANDROID_ADB_SERVER_PORT":
                        exported = m.group(2)
                    else:
                        exported_sock = m.group(2)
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
    args, j, first, cli_port, cli_sock = words[i + 1:], 0, None, None, None
    while j < len(args):
        a = args[j]
        if a == "-P" and j + 1 < len(args):
            port = cli_port = args[j + 1]; j += 2
        elif a.startswith("-P") and len(a) > 2:
            port = cli_port = a[2:]; j += 1
        elif a == "-L" and j + 1 < len(args):
            cli_sock = args[j + 1]; j += 2
        elif a in ("-s", "-t", "-H", "--one-device") and j + 1 < len(args):
            j += 2
        elif a.startswith("-") and a not in NO_SERVER:
            j += 1
        else:
            first = a
            break
    # precedence as in adb: -L, then -P/-H on the command line, then ADB_SERVER_SOCKET, then the port var
    if cli_sock is not None or (cli_port is None and (sock if sock is not None else exported_sock)):
        eff_sock = cli_sock if cli_sock is not None else (sock if sock is not None else exported_sock)
        if bad_socket(eff_sock):
            problem = (" ".join(words), "a server socket on 5037")
            break
        continue  # the server is named by a socket that is not 5037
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
