#!/usr/bin/env bash
# Strict differential suite: run each case with the binary under test and with stock adb against the
# SAME private adb server, capture stdout, stderr and exit status to files, compare with cmp.
# (bench/run.sh same_stdout is not enough: $(...) strips trailing newlines, drops stderr and ignores
# stock's exit status.) Runs ONLY on private ports, never 5037 (shared machine-wide).
#
#   DIFF_SERIAL=emulator-5582 DIFF_PORT=5141 DIFF_EMPTY_PORT=5143 [ADB_BIN=target/release/adb2] \
#     [STOCK_ADB=adb] [LABEL=...] bench/diff.sh
#   DIFF_EMPTY_PORT  REQUIRED. A second private port where a device-less server is started for the
#                    "no device" case; nothing may already listen there; only what this script
#                    started is killed. Hidden from USB with ADB_USB=0 (AOSP client/main.cpp:142 calls
#                    usb_init() unless ADB_USB=0; ADB_LIBUSB does not hide devices, transport_usb.cpp:178-188)
#                    and from emulators with ADB_LOCAL_TRANSPORT_MAX_PORT=5554 (transport_emulator.cpp:55-63).
#   DIFF_ALLOW_SKIP=1  without it any SKIP makes the run exit 3 (a skipped case hides regressions).
#   DIFF_CONSOLE_PORT  emulator console port (default: from DIFF_SERIAL emulator-N). The multi-device
#                    case forces a 2nd transport with `adb connect 127.0.0.1:<console+1>` and disconnects it.
# Cases: shell true | exit 7 | stderr | stdin pipe (real pipe) | binary exec-out of a fixed fixture |
#        devices | devices -l | bad serial | no device | multiple devices.
# The fixture is created once (bench/fixtures/diff-4096.bin, gitignored) and pushed once per run.
# Result: bench/results/diff-<LABEL>/<timestamp>-<pid>/{results.tsv,SUMMARY.md,env.txt,<case>/ for FAILs}
# Exit: 0 all PASS | 1 any FAIL | 2 usage | 3 SKIP present | 4 fixture/setup failure.
set -uo pipefail
# Caller environment must not leak into either side: ANDROID_SERIAL would turn "no device" into
# "device not found" yet still PASS on both; the socket/address vars could bypass the port guard.
unset ANDROID_SERIAL ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ADB2_JSON ADB2_STOCK_ADB ADB2_PASSTHROUGH_DEPTH
: "${DIFF_SERIAL:?set DIFF_SERIAL}"
: "${DIFF_EMPTY_PORT:?set DIFF_EMPTY_PORT (the no-device case is mandatory)}"
PORT="${DIFF_PORT:-5141}"
EMPTY="$DIFF_EMPTY_PORT"
for p in "$PORT" "$EMPTY"; do
  [[ $p =~ ^[0-9]+$ ]] || { echo "port must be numeric: '$p'" >&2; exit 2; }
  [ "$((10#$p))" -eq 5037 ] && { echo "refusing to run on shared port 5037" >&2; exit 2; }
done
PORT=$((10#$PORT)); EMPTY=$((10#$EMPTY))
[ "$EMPTY" -eq "$PORT" ] && { echo "DIFF_EMPTY_PORT must differ from DIFF_PORT" >&2; exit 2; }
if lsof -nP -iTCP:"$EMPTY" -sTCP:LISTEN >/dev/null 2>&1; then
  echo "something already listens on $EMPTY; refusing (would kill a server we did not start)" >&2; exit 2
fi
S=$DIFF_SERIAL
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
BIN="${ADB_BIN:-adb}"
STOCK="${STOCK_ADB:-adb}"
LABEL="${LABEL:-stock}"
if [ -z "${ADB_BIN:-}" ]; then case $LABEL in stock*) ;; *) echo "LABEL '$LABEL' without ADB_BIN: label must start with 'stock'" >&2; exit 2;; esac; fi
for b in "$BIN" "$STOCK"; do command -v "$b" >/dev/null 2>&1 || { echo "not executable: $b" >&2; exit 2; }; done
OUT=bench/results/diff-$LABEL/$(date +%Y%m%d-%H%M%S)-$$
FIX=bench/fixtures; FIXF=$FIX/diff-4096.bin
DEV=/data/local/tmp/adb2-diff
WORK=$(mktemp -d)
mkdir -p "$OUT" "$FIX"
[ -f "$FIXF" ] || head -c 4096 /dev/urandom > "$FIXF"
CONSOLE=${DIFF_CONSOLE_PORT:-${S#emulator-}}
STARTED_EMPTY=0; CONNECTED=""

R() { ANDROID_ADB_SERVER_PORT=$PORT "$STOCK" "$@"; }
cleanup() {
  [ "$STARTED_EMPTY" = 1 ] && ANDROID_ADB_SERVER_PORT=$EMPTY "$STOCK" kill-server >/dev/null 2>&1
  [ -n "$CONNECTED" ] && R disconnect "$CONNECTED" >/dev/null 2>&1
  R -s "$S" shell "rm -rf $DEV" >/dev/null 2>&1
  rm -rf "$WORK"
}
trap cleanup EXIT

# Start servers with stock first so "daemon not running" chatter never lands in a captured stream.
R start-server >/dev/null 2>&1
ANDROID_ADB_SERVER_PORT=$EMPTY ADB_USB=0 ADB_LOCAL_TRANSPORT_MAX_PORT=5554 ADB_MDNS=0 \
  "$STOCK" start-server >/dev/null 2>&1 && STARTED_EMPTY=1
EMPTY_N=$(ANDROID_ADB_SERVER_PORT=$EMPTY "$STOCK" devices | tail -n +2 | grep -c .)
[ "$EMPTY_N" = 0 ] || { echo "server on $EMPTY is not empty ($EMPTY_N devices)" >&2; exit 4; }

R -s "$S" shell "rm -rf $DEV; mkdir -p $DEV" >/dev/null
R -s "$S" push "$FIXF" $DEV/fixture.bin >/dev/null 2>&1 || { echo "fixture push failed" >&2; exit 4; }
FIX_SHA=$(shasum -a 256 "$FIXF" | cut -d' ' -f1)
[ "$(R -s "$S" shell "sha256sum $DEV/fixture.bin" | cut -d' ' -f1)" = "$FIX_SHA" ] || { echo "fixture hash mismatch on device" >&2; exit 4; }

{ echo "date: $(date -u +%FT%TZ)"; echo "label: $LABEL"; echo "bin: $BIN"; "$BIN" version 2>&1 | head -2
  echo "stock: $STOCK"; "$STOCK" version 2>&1 | head -2
  echo "serial: $S port: $PORT empty-port: $EMPTY"
  echo "fixture sha256: $FIX_SHA"; } > "$OUT/env.txt"

# capture DIR PORT STDINMODE BIN ARGS... : writes DIR/{out,err,rc}. STDINMODE: null | pipe-hi.
# The wrapper turns a failed exec into rc 127 (plain perl exec failure would exit 0 = false PASS).
capture() {
  local d=$1 port=$2 in=$3 bin=$4; shift 4
  local run='alarm 60; exec @ARGV or do { print STDERR "exec failed: $!\n"; exit 127 }'
  if [ "$in" = pipe-hi ]; then
    printf 'hi\n' | ANDROID_ADB_SERVER_PORT=$port perl -e "$run" "$bin" "$@" > "$d/out" 2> "$d/err"
  else
    ANDROID_ADB_SERVER_PORT=$port perl -e "$run" "$bin" "$@" < /dev/null > "$d/out" 2> "$d/err"
  fi
  echo $? > "$d/rc"
}

: > "$OUT/results.tsv"
FAILS=0
# run_case NAME PORT STDIN ARGS...
run_case() {
  local name=$1 port=$2 in=$3; shift 3
  local d="$WORK/$name"; mkdir -p "$d/a" "$d/s"
  capture "$d/a" "$port" "$in" "$BIN" "$@"
  capture "$d/s" "$port" "$in" "$STOCK" "$@"
  local bad=""
  for f in out err rc; do cmp -s "$d/a/$f" "$d/s/$f" || bad="$bad $f"; done
  if [ "$(cat "$d/a/rc")" = 142 ] || [ "$(cat "$d/s/rc")" = 142 ]; then bad="$bad TIMEOUT(rc142)"; fi
  if [ -z "$bad" ]; then
    printf 'PASS\t%s\tstock rc=%s out=%sB err=%sB\n' "$name" "$(cat "$d/s/rc")" "$(wc -c < "$d/s/out" | tr -d ' ')" "$(wc -c < "$d/s/err" | tr -d ' ')" >> "$OUT/results.tsv"
  else
    printf 'FAIL\t%s\tdiffers in:%s (stock rc=%s, bin rc=%s)\n' "$name" "$bad" "$(cat "$d/s/rc")" "$(cat "$d/a/rc")" >> "$OUT/results.tsv"
    mkdir -p "$OUT/$name"; cp -R "$d/a" "$OUT/$name/bin"; cp -R "$d/s" "$OUT/$name/stock"
    printf '%s\n' "$@" > "$OUT/$name/argv"; FAILS=$((FAILS+1))
  fi
}
skip() { printf 'SKIP\t%s\t%s\n' "$1" "$2" >> "$OUT/results.tsv"; }

N=null
run_case shell-true       "$PORT" $N -s "$S" shell true
run_case shell-exit7      "$PORT" $N -s "$S" shell 'exit 7'
run_case shell-stderr     "$PORT" $N -s "$S" shell 'echo x >&2'
run_case shell-stdin-pipe "$PORT" pipe-hi -s "$S" shell cat
run_case exec-out-binary  "$PORT" $N -s "$S" exec-out cat $DEV/fixture.bin
run_case devices          "$PORT" $N devices
run_case devices-l        "$PORT" $N devices -l
run_case bad-serial       "$PORT" $N -s no-such-serial-xyz shell true
run_case no-device        "$EMPTY" $N shell true
NDEV=$(R devices | tail -n +2 | grep -c 'device$')
if [ "$NDEV" -le 1 ] && [[ $CONSOLE =~ ^[0-9]+$ ]]; then
  # Same emulator over a second transport: `adb connect` to its adb port (console+1).
  R connect "127.0.0.1:$((CONSOLE+1))" >/dev/null 2>&1 && CONNECTED="127.0.0.1:$((CONSOLE+1))"
  NDEV=$(R devices | tail -n +2 | grep -c 'device$')
fi
if [ "$NDEV" -gt 1 ]; then
  run_case multi-device   "$PORT" $N shell true
else
  skip multi-device "only $NDEV device attached and forcing a second transport failed"
fi

PASS=$(grep -c '^PASS' "$OUT/results.tsv"); SK=$(grep -c '^SKIP' "$OUT/results.tsv")
{ echo "# diff-$LABEL: $PASS PASS, $FAILS FAIL, $SK SKIP"; echo; echo '| result | case | detail |'; echo '|---|---|---|'
  awk -F'\t' '{printf "| %s | %s | %s |\n",$1,$2,$3}' "$OUT/results.tsv"; } > "$OUT/SUMMARY.md"
cat "$OUT/SUMMARY.md"; echo "results: $OUT"
[ "$FAILS" = 0 ] || exit 1
[ "$SK" = 0 ] || [ "${DIFF_ALLOW_SKIP:-}" = 1 ] || { echo "SKIP present and DIFF_ALLOW_SKIP!=1" >&2; exit 3; }
