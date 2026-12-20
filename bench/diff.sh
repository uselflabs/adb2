#!/usr/bin/env bash
# Strict differential suite: run each case with the binary under test and with stock adb against the
# SAME private adb server, capture stdout, stderr and exit status to files, compare with cmp.
# (bench/run.sh same_stdout is not enough: $(...) strips trailing newlines, drops stderr and ignores
# stock's exit status.) Runs ONLY on private ports, never 5037 (shared machine-wide).
#
#   DIFF_SERIAL=emulator-5582 DIFF_PORT=5141 [DIFF_EMPTY_PORT=5143] [ADB_BIN=target/release/adb2] \
#     [STOCK_ADB=adb] [LABEL=stock] bench/diff.sh
#   DIFF_EMPTY_PORT  a second private port; a server with no devices is started there for the
#                    "no device" case and killed at the end. Unset => that case is a recorded SKIP.
# Cases: shell true | exit 7 | stderr | stdin pipe | binary exec-out of a fixed fixture | devices |
#        devices -l | bad serial | no device | multiple devices (SKIP unless >1 device attached).
# The fixture is created once (bench/fixtures/diff-4096.bin, gitignored) and pushed once per run;
# no fresh randomness is compared. Nondeterministic output is never compared.
# Result: bench/results/diff-<LABEL>/<timestamp>/{results.tsv,SUMMARY.md,env.txt,<case>/ for FAILs}
# Exit status: 0 all PASS (SKIPs allowed), 1 any FAIL, 2 usage.
set -uo pipefail
: "${DIFF_SERIAL:?set DIFF_SERIAL}"
PORT="${DIFF_PORT:-5141}"
EMPTY="${DIFF_EMPTY_PORT:-}"
for p in "$PORT" "$EMPTY"; do
  [ "$p" = 5037 ] && { echo "refusing to run on shared port 5037" >&2; exit 2; }
done
[ -n "$EMPTY" ] && [ "$EMPTY" = "$PORT" ] && { echo "DIFF_EMPTY_PORT must differ from DIFF_PORT" >&2; exit 2; }
S=$DIFF_SERIAL
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
BIN="${ADB_BIN:-adb}"
STOCK="${STOCK_ADB:-adb}"
LABEL="${LABEL:-stock}"
OUT=bench/results/diff-$LABEL/$(date +%Y%m%d-%H%M%S)
FIX=bench/fixtures; FIXF=$FIX/diff-4096.bin
DEV=/data/local/tmp/adb2-diff
WORK=$(mktemp -d)
mkdir -p "$OUT" "$FIX"
[ -f "$FIXF" ] || head -c 4096 /dev/urandom > "$FIXF"
printf 'hi\n' > "$WORK/hi.txt"

cleanup() {
  [ -n "$EMPTY" ] && ANDROID_ADB_SERVER_PORT=$EMPTY "$STOCK" kill-server >/dev/null 2>&1
  ANDROID_ADB_SERVER_PORT=$PORT "$STOCK" -s "$S" shell "rm -rf $DEV" >/dev/null 2>&1
  rm -rf "$WORK"
}
trap cleanup EXIT

# Start servers with stock first so "daemon not running" chatter never lands in a captured stream.
ANDROID_ADB_SERVER_PORT=$PORT "$STOCK" start-server >/dev/null 2>&1
if [ -n "$EMPTY" ]; then
  # Emulators on the scan range and USB phones would show up on any server; hide them from the empty one.
  ANDROID_ADB_SERVER_PORT=$EMPTY ADB_LOCAL_TRANSPORT_MAX_PORT=5554 ADB_LIBUSB=1 ADB_MDNS=0 ADB_MDNS_AUTO_CONNECT= \
    "$STOCK" start-server >/dev/null 2>&1
  EMPTY_N=$(ANDROID_ADB_SERVER_PORT=$EMPTY "$STOCK" devices | tail -n +2 | grep -c .)
  [ "$EMPTY_N" = 0 ] || { echo "server on $EMPTY is not empty ($EMPTY_N devices); no-device case will be SKIP" >&2; }
fi

R() { ANDROID_ADB_SERVER_PORT=$PORT "$STOCK" "$@"; }
R -s "$S" shell "rm -rf $DEV; mkdir -p $DEV" >/dev/null
R -s "$S" push "$FIXF" $DEV/fixture.bin >/dev/null 2>&1 || { echo "fixture push failed" >&2; exit 2; }
FIX_SHA=$(shasum -a 256 "$FIXF" | cut -d' ' -f1)
[ "$(R -s "$S" shell "sha256sum $DEV/fixture.bin" | cut -d' ' -f1)" = "$FIX_SHA" ] || { echo "fixture hash mismatch on device" >&2; exit 2; }

{ echo "date: $(date -u +%FT%TZ)"; echo "label: $LABEL"; echo "bin: $BIN"; "$BIN" version 2>&1 | head -2
  echo "stock: $STOCK"; "$STOCK" version 2>&1 | head -2
  echo "serial: $S port: $PORT empty-port: ${EMPTY:-none}"
  echo "fixture sha256: $FIX_SHA"; } > "$OUT/env.txt"

# capture DIR PORT STDIN BIN ARGS... : writes DIR/{out,err,rc}
capture() {
  local d=$1 port=$2 in=$3 bin=$4; shift 4
  ANDROID_ADB_SERVER_PORT=$port perl -e 'alarm 60; exec @ARGV' "$bin" "$@" < "$in" > "$d/out" 2> "$d/err"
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
  if [ -z "$bad" ]; then
    printf 'PASS\t%s\tstock rc=%s out=%sB err=%sB\n' "$name" "$(cat "$d/s/rc")" "$(wc -c < "$d/s/out" | tr -d ' ')" "$(wc -c < "$d/s/err" | tr -d ' ')" >> "$OUT/results.tsv"
  else
    printf 'FAIL\t%s\tdiffers in:%s (stock rc=%s, bin rc=%s)\n' "$name" "$bad" "$(cat "$d/s/rc")" "$(cat "$d/a/rc")" >> "$OUT/results.tsv"
    mkdir -p "$OUT/$name"; cp -R "$d/a" "$OUT/$name/bin"; cp -R "$d/s" "$OUT/$name/stock"
    printf '%s\n' "$@" > "$OUT/$name/argv"; FAILS=$((FAILS+1))
  fi
}
skip() { printf 'SKIP\t%s\t%s\n' "$1" "$2" >> "$OUT/results.tsv"; }

N=/dev/null
run_case shell-true       "$PORT" $N -s "$S" shell true
run_case shell-exit7      "$PORT" $N -s "$S" shell 'exit 7'
run_case shell-stderr     "$PORT" $N -s "$S" shell 'echo x >&2'
run_case shell-stdin-pipe "$PORT" "$WORK/hi.txt" -s "$S" shell cat
run_case exec-out-binary  "$PORT" $N -s "$S" exec-out cat $DEV/fixture.bin
run_case devices          "$PORT" $N devices
run_case devices-l        "$PORT" $N devices -l
run_case bad-serial       "$PORT" $N -s no-such-serial-xyz shell true
if [ -n "$EMPTY" ] && [ "${EMPTY_N:-1}" = 0 ]; then
  run_case no-device      "$EMPTY" $N shell true
else
  skip no-device "no empty server (set DIFF_EMPTY_PORT, server must have 0 devices)"
fi
NDEV=$(R devices | tail -n +2 | grep -c 'device$')
if [ "$NDEV" -gt 1 ]; then
  run_case multi-device   "$PORT" $N shell true
else
  skip multi-device "only $NDEV device attached"
fi

PASS=$(grep -c '^PASS' "$OUT/results.tsv"); SK=$(grep -c '^SKIP' "$OUT/results.tsv")
{ echo "# diff-$LABEL: $PASS PASS, $FAILS FAIL, $SK SKIP"; echo; echo '| result | case | detail |'; echo '|---|---|---|'
  awk -F'\t' '{printf "| %s | %s | %s |\n",$1,$2,$3}' "$OUT/results.tsv"; } > "$OUT/SUMMARY.md"
cat "$OUT/SUMMARY.md"; echo "results: $OUT"
[ "$FAILS" = 0 ]
