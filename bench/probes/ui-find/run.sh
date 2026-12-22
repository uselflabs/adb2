#!/usr/bin/env bash
# #73 slice 3 benchmark: `ui dump` / `ui find` / the `uiautomator dump` passthrough against stock's
# recipe on the same device in the same session, in the order stock -> adb2 -> stock (the second
# stock block is the drift gate, <= 15%, `bench/compare.py --max-drift 15`). A helper holds the
# UiAutomation slot, so stock cannot run while it lives: the blocks are not interleaved and the
# helper is released between them.
#
#   PORT=51xx SERIAL=<serial> [ADB2=target/release/adb2] [ADB=adb] [TAG=emulator] [RUNS=30] \
#     [SKIP_TTL_EXIT=1] bench/probes/ui-find/run.sh
#
# Writes bench/results/ui-find/<ts>-<TAG>/{stock1,adb2,stock2}/<case>.json (hyperfine), env.txt,
# idle.txt (helper idle CPU and TTL exit), SUMMARY.md. Release builds only; any serial, any private
# server port (never 5037). Plain `uiautomator dump F` + `exec-out cat F` is stock's recipe.
set -uo pipefail
: "${PORT:?}" "${SERIAL:?}"
# a number, compared as one: stock reads the port with ParseInt, so 05037 is 5037
# (client/commandline.cpp:1671, android-17.0.0_r2)
case $PORT in ''|*[!0-9]*) echo "PORT must be a number" >&2; exit 2 ;; esac
[ $((10#$PORT)) -eq 5037 ] && { echo "refusing port 5037" >&2; exit 2; }
export SERIAL
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$ROOT"
ADB2=${ADB2:-target/release/adb2}
ADB=${ADB:-adb}
# no default: a phone run that forgot TAG would record the screen text as an emulator's
: "${TAG:?set TAG=emulator-<n> or a-phone-name; only emulator* records the screen text}"
RUNS=${RUNS:-30}
OUT=bench/results/ui-find/$(date +%Y%m%d-%H%M%S)-$TAG
mkdir -p "$OUT"/{stock1,adb2,stock2,cmds}
export ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE
F=/data/local/tmp/adb2-bench-ui-$$.xml
# a fresh host state dir means a fresh secret, so a fresh /data/local/tmp/adb2-ui-<hash>/ on the device
# (hash = the first 8 hex digits of sha256(secret), `ui_helper::device_dir`). Only that dir is removed:
# the device may be shared with other sessions' helpers.
own_dir() { [ -s "$STATE/secret" ] && echo "/data/local/tmp/adb2-ui-$(shasum -a 256 "$STATE/secret" | cut -c1-8)"; }
# hyperfine records the command line it ran, which holds the serial. Runs from the EXIT trap so that
# every way out (verify failure, load gate, a signal) leaves it redacted. The find text never reaches
# a command line (the wrappers read $FIND_TEXT), so only the serial is replaced; in .json files only
# inside string literals, so no number is touched.
redact() {
  [ -d "$OUT" ] || return 0
  python3 -I - "$OUT" "$SERIAL" <<'PY'
import os, re, sys
out, serial = sys.argv[1:3]
strings = re.compile(r'"(?:[^"\\]|\\.)*"')
for d, _, names in os.walk(out):
    for n in names:
        p = os.path.join(d, n)
        raw = open(p, "rb").read().decode("utf-8", "surrogateescape")
        if n.endswith(".json"):
            new = strings.sub(lambda m: m.group().replace(serial, "<serial>"), raw)
        else:
            new = raw.replace(serial, "<serial>")
        if new != raw:
            open(p, "wb").write(new.encode("utf-8", "surrogateescape"))
PY
}
cleanup() {
  "$ADB2" -s "$SERIAL" ui release >/dev/null 2>&1
  "$ADB" -s "$SERIAL" shell "rm -f $F" >/dev/null 2>&1
  d=$(own_dir)
  if echo "$d" | grep -Eq '^/data/local/tmp/adb2-ui-[0-9a-f]{8}$'; then
    "$ADB" -s "$SERIAL" shell "rm -rf $d" >/dev/null 2>&1; echo "removed device dir $d" >> "$OUT/cleanup.txt"
  fi
  rm -rf "$STATE"
  # the verify dumps (v.*) hold the whole screen: only an emulator's is nobody's text. On the success
  # path they are removed earlier; this covers every other way out.
  case $TAG in emulator*) ;; *) rm -f "$OUT"/v.* ;; esac
  redact
}
trap cleanup EXIT
if pgrep -x rustc >/dev/null; then echo "rustc is running: timings would be polluted" >&2; exit 3; fi
LOAD1=$(sysctl -n vm.loadavg | awk '{print $2}')
awk -v l="$LOAD1" 'BEGIN{exit !(l<8)}' || { echo "load1 $LOAD1 >= 8" >&2; exit 3; }
case $SERIAL in
  emulator-*) TRANSPORT="emulator TCP" ;;
  *:*) TRANSPORT="TCP/wifi" ;;
  *) TRANSPORT="USB ($("$ADB" -s "$SERIAL" get-devpath 2>/dev/null))" ;;
esac
{ echo "date: $(date -u +%FT%TZ)"; echo "serial: <serial>"; echo "transport: $TRANSPORT"; echo "port: $PORT"
  echo "adb: $("$ADB" version | head -1)"; echo "adb2: $("$ADB2" --version 2>&1 | head -1)"
  echo "adb2-sha256: $(shasum -a 256 "$ADB2" | cut -d' ' -f1)"; echo "adb-sha256: $(shasum -a 256 "$(command -v "$ADB")" | cut -d' ' -f1)"
  echo "git: $(git rev-parse HEAD) $(git status --porcelain -- . ':!bench/results' | wc -l | tr -d ' ') uncommitted paths"
  echo "android: $("$ADB" -s "$SERIAL" shell getprop ro.build.version.release)"
  echo "model: $("$ADB" -s "$SERIAL" shell getprop ro.product.model)"
  echo "boot_id: $("$ADB" -s "$SERIAL" shell cat /proc/sys/kernel/random/boot_id | tr -d '\r')"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"; echo "runs: $RUNS"; } > "$OUT/env.txt"

# the text to find: the first non-empty `text` that exactly one node of the current screen has
"$ADB2" -s "$SERIAL" ui release >/dev/null 2>&1
FIND_TEXT=$("$ADB" -s "$SERIAL" shell "rm -f $F; uiautomator dump $F >/dev/null 2>&1; cat $F; rm -f $F" \
  | python3 -I -c 'import sys,collections,xml.etree.ElementTree as E
ts=[n.get("text") for n in E.fromstring(sys.stdin.buffer.read()).iter("node")]
c=collections.Counter(ts)
for t in ts:
    if t and c[t]==1 and ":" not in t and "\"" not in t and "&" not in t and "\x27" not in t: print(t); break')
[ -n "$FIND_TEXT" ] || { echo "no node with a unique text on this screen: open an app screen first" >&2; exit 4; }
# the screen text only goes into the record for an emulator: a personal phone shows personal text
case $TAG in emulator*) echo "find-text: $FIND_TEXT" >> "$OUT/env.txt" ;; esac
export FIND_TEXT

# wrapper scripts: both arms pay the same bash start. The `*_direct` cases drop it, except
# `ui_find_direct`, which needs the wrapper to keep the find text off its command line and so repeats `ui_find`.
# `ui_dump_cold` is the other exception: only its stock arm has a wrapper, so stock alone pays a bash start.
A2="$ROOT/$ADB2"; [ "${ADB2#/}" != "$ADB2" ] && A2=$ADB2
mk() { printf '#!/bin/bash\n%s\n' "$2" > "$OUT/cmds/$1.sh"; chmod +x "$OUT/cmds/$1.sh"; }
export ANDROID_ADB_SERVER_PORT ADB2_STATE_DIR
mk stock-dump  "$ADB -s \"\$SERIAL\" shell uiautomator dump $F >/dev/null; $ADB -s \"\$SERIAL\" exec-out cat $F"
mk stock-find  "$ADB -s \"\$SERIAL\" shell uiautomator dump $F >/dev/null; $ADB -s \"\$SERIAL\" exec-out cat $F | xmllint --xpath \"//node[@text='\$FIND_TEXT']/@bounds\" - 2>/dev/null"
mk adb2-dump   "exec $A2 -s \"\$SERIAL\" ui dump --via agent"
mk adb2-find   "exec $A2 -s \"\$SERIAL\" ui find --via agent --text \"\$FIND_TEXT\""
mk adb2-find-direct "exec $A2 -s \"\$SERIAL\" ui find --via agent --text \"\$FIND_TEXT\""
mk adb2-pass   "exec $A2 -s \"\$SERIAL\" exec-out uiautomator dump /dev/tty"
mk stock-pass  "exec $ADB -s \"\$SERIAL\" exec-out uiautomator dump /dev/tty"

HF() { # name dir prep? command...   (hyperfine, wall clock, output discarded)
  local n=$1 d=$2 prep=$3 runs=$4 warm=$5; shift 5
  local extra=(); [ -n "$prep" ] && extra=(--prepare "$prep")
  hyperfine -N -w "$warm" -r "$runs" ${extra[@]+"${extra[@]}"} --export-json "$OUT/$d/$n.json" --output null -n "$n" "$@" >> "$OUT/hyperfine.log" 2>&1 \
    || echo "hyperfine failed for $n" >> "$OUT/FAILED.txt"
  python3 -I bench/probes/ui-find/line.py "$OUT/$d/$n.json" "$n"
}

stock_block() { # dir
  local d=$1
  echo "== $d (stock recipe, no helper)"
  "$A2" -s "$SERIAL" ui release >/dev/null 2>&1
  HF ui_dump       "$d" "" 8 1 "$OUT/cmds/stock-dump.sh"
  HF ui_dump_cold  "$d" "" 8 1 "$OUT/cmds/stock-dump.sh"
  HF ui_find       "$d" "" 8 1 "$OUT/cmds/stock-find.sh"
  HF ui_pass_tty   "$d" "" 8 1 "$OUT/cmds/stock-pass.sh"
  python3 -I bench/probes/ui-find/serve_bench.py "$A2" "$SERIAL" "$PORT" ui.dump stock 8 "$OUT/$d/ui_dump_serve.json" 1 | sed 's/^/  /'
}
# --- verification (not timed): the adb2 arms must give stock's bytes, and by the route claimed ---
VL=$OUT/via.log
fail() { echo "VERIFY FAILED: $*" | tee -a "$OUT/FAILED.txt"; exit 6; }
echo "== verify"
"$A2" -s "$SERIAL" ui release >/dev/null 2>&1
"$OUT/cmds/stock-dump.sh" > "$OUT/v.dump.A" 2>/dev/null
"$OUT/cmds/stock-pass.sh" > "$OUT/v.pass.A" 2>/dev/null
"$OUT/cmds/stock-find.sh" > "$OUT/v.find.A" 2>/dev/null
: > "$VL"; ADB2_VIA_LOG=$VL "$A2" -s "$SERIAL" ui dump >/dev/null
grep -qx agent "$VL" || fail "cold ui dump did not use the helper ($(sort -u "$VL" | tr '\n' ' '))"
: > "$VL"; ADB2_VIA_LOG=$VL "$OUT/cmds/adb2-dump.sh" > "$OUT/v.dump.H" 2>/dev/null
[ "$(sort -u "$VL")" = agent ] || fail "warm ui dump route: $(sort -u "$VL" | tr '\n' ' ')"
: > "$VL"; ADB2_VIA_LOG=$VL "$OUT/cmds/adb2-pass.sh" > "$OUT/v.pass.H" 2>/dev/null
grep -qx ui-helper "$VL" || fail "the passthrough was not served by the helper ($(sort -u "$VL" | tr '\n' ' '))"
: > "$VL"; ADB2_VIA_LOG=$VL "$OUT/cmds/adb2-find.sh" > "$OUT/v.find.H" 2>/dev/null
[ "$(sort -u "$VL")" = agent ] || fail "warm ui find route: $(sort -u "$VL" | tr '\n' ' ')"
"$A2" -s "$SERIAL" ui release >/dev/null 2>&1
"$OUT/cmds/stock-dump.sh" > "$OUT/v.dump.B" 2>/dev/null
"$OUT/cmds/stock-pass.sh" > "$OUT/v.pass.B" 2>/dev/null
for k in dump pass; do
  if cmp -s "$OUT/v.$k.H" "$OUT/v.$k.A" || cmp -s "$OUT/v.$k.H" "$OUT/v.$k.B"; then echo "  $k: adb2 == stock (cmp, bracketed by two stock runs)"
  else fail "$k: adb2 output differs from stock before and after"; fi
done
# find: as many lines as xmllint finds nodes, and the same bounds
NFIND=$(wc -l < "$OUT/v.find.H" | tr -d ' ')
NSTOCK=$(xmllint --xpath "count(//node[@text='$FIND_TEXT'])" "$OUT/v.dump.A" 2>/dev/null)
[ "$NFIND" = "${NSTOCK%.*}" ] && [ "$NFIND" -ge 1 ] || fail "find: adb2 found $NFIND node(s), xmllint $NSTOCK"
python3 -I - "$OUT/v.find.H" "$OUT/v.find.A" <<'PY' || fail "find: bounds differ from xmllint's"
import re, sys
mine = sorted(l.split("\t")[2] for l in open(sys.argv[1]).read().splitlines())
ref = sorted("%s,%s,%s,%s" % m for m in re.findall(r'bounds="\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]"', open(sys.argv[2]).read()))
sys.exit(0 if mine == ref else 1)
PY
echo "  find: $NFIND match(es), same count and bounds as xmllint on stock's dump"
rm -f "$OUT"/v.*  # the dumps carry the screen's text; the verdicts above are the record

stock_block stock1

echo "== adb2 (helper)"
"$A2" -s "$SERIAL" ui release >/dev/null 2>&1
# cold: no helper process before each run (the run starts one; the jar is already on the device)
HF ui_dump_cold  adb2 "$A2 -s $SERIAL ui release" 8 0 "$A2 -s $SERIAL ui dump"
"$A2" -s "$SERIAL" ui dump >/dev/null            # warm it
HF ui_dump        adb2 "" "$RUNS" 5 "$OUT/cmds/adb2-dump.sh"
HF ui_dump_direct adb2 "" "$RUNS" 5 "$A2 -s $SERIAL ui dump --via agent"
HF ui_find        adb2 "" "$RUNS" 5 "$OUT/cmds/adb2-find.sh"
HF ui_find_direct adb2 "" "$RUNS" 5 "$OUT/cmds/adb2-find-direct.sh"
HF ui_pass_tty    adb2 "" "$RUNS" 5 "$OUT/cmds/adb2-pass.sh"
python3 -I bench/probes/ui-find/serve_bench.py "$A2" "$SERIAL" "$PORT" ui.dump agent 100 "$OUT/adb2/ui_dump_serve.json" 5 | sed 's/^/  /'
python3 -I bench/probes/ui-find/serve_bench.py "$A2" "$SERIAL" "$PORT" ui.find agent 100 "$OUT/adb2/ui_find_serve.json" 5 | sed 's/^/  /'

# acceptance 4: helper idle CPU over 30 s, and exit on TTL
echo "== helper idle CPU and TTL exit"
{
  "$A2" -s "$SERIAL" ui release >/dev/null 2>&1
  "$A2" -s "$SERIAL" ui dump >/dev/null
  PID=$("$ADB" -s "$SERIAL" shell "for p in /proc/[0-9]*; do grep -l '[d]ev.adb2.ui.UiHelper' \$p/cmdline 2>/dev/null; done" | head -1 | sed 's#/proc/##; s#/cmdline##' | tr -d '\r')
  case $PID in ''|*[!0-9]*) echo "NO HELPER PID FOUND on the device (got '$PID'): idle and TTL checks not made"; PID="" ;; esac
  ticks() { "$ADB" -s "$SERIAL" shell "cat /proc/$PID/stat" | sed 's/.*) //' | awk '{print $12+$13}'; }
  [ -n "$PID" ] || exit 0
  echo "helper pid on the device: $PID, slot held (ui TTL 120 s)"
  HZ=$("$ADB" -s "$SERIAL" shell getconf CLK_TCK | tr -d '\r')
  T0=$(ticks); S0=$(date +%s); sleep 30; T1=$(ticks); S1=$(date +%s)
  echo "idle window, slot held: $((T1-T0)) clock ticks (1 tick = 1/$HZ s) in $((S1-S0)) s"
  "$A2" -s "$SERIAL" ui dump --ttl 1 >/dev/null; LAST=$(date +%s); sleep 4   # LAST: the last request; the ui TTL drops the slot, the process stays
  T2=$(ticks); S2=$(date +%s); sleep 30; T3=$(ticks); S3=$(date +%s)
  echo "idle window, slot dropped (process only): $((T3-T2)) clock ticks in $((S3-S2)) s"
  if [ -z "${SKIP_TTL_EXIT:-}" ]; then
    # the process TTL (default 300 s) counts from the last request, LAST above. A device that does
    # not answer is "unknown", never "gone".
    state() { "$ADB" -s "$SERIAL" shell "[ -d /proc/$PID ] && echo alive || echo gone" 2>/dev/null | tr -d '\r'; }
    while :; do
      st=$(state)
      [ "$st" = alive ] || break
      [ $(( $(date +%s) - LAST )) -gt 420 ] && break
      sleep 5
    done
    case $st in
      gone) echo "TTL exit: helper gone $(( $(date +%s) - LAST )) s after its last request (process TTL 300 s; polled every 5 s)" ;;
      alive) echo "TTL EXIT FAILED: helper still alive 420 s after its last request" ;;
      *) echo "TTL exit UNKNOWN: the device did not answer ('$st')" ;;
    esac
  fi
} 2>&1 | tee "$OUT/idle.txt"

"$A2" -s "$SERIAL" ui release >/dev/null 2>&1
stock_block stock2

{
  echo "# ui-find bench ($TAG, $TRANSPORT)"; echo
  echo "drift gate (stock1 vs stock2, 15%):"; echo '```'
  python3 -I bench/compare.py "$OUT/stock1" "$OUT/stock2" --max-drift 15; echo "exit: $?"; echo '```'; echo
  echo "Labels: stock \`ui_dump_serve\` is adb2's own shell-v2 recipe inside one serve session (the in-session comparator), not stock adb; \`ui_dump_cold\` means no helper process, the jar already pushed, and only its stock arm runs through a bash wrapper (one bash start charged to stock alone); \`ui_dump\`, \`ui_find\`, \`ui_pass_tty\` run through a bash wrapper on both arms, \`*_direct\` are adb2 alone, except \`ui_find_direct\`, which runs through the same \`exec\` wrapper as \`ui_find\` (the find text is kept off the recorded command line, so it is a repeat of \`ui_find\`, not a wrapper-free arm; the wrapper-free numbers in earlier result dirs are not comparable) (stock's recipe is two processes, so it has no direct arm)."; echo
  echo "adb2 against stock1 (compare.py, same names):"; echo '```'
  python3 -I bench/compare.py "$OUT/stock1" "$OUT/adb2"; echo '```'
  echo "adb2 against stock2:"; echo '```'; python3 -I bench/compare.py "$OUT/stock2" "$OUT/adb2"; echo '```'
} > "$OUT/SUMMARY.md"
echo "results: $OUT"
