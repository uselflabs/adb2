#!/usr/bin/env bash
# Screencap probe (refs #74): byte cmp of `exec-out screencap -p` (stock vs adb2) on a static screen, interleaved timing,
# and the device-side floors (time of `screencap -p >/dev/null` and raw `screencap >/dev/null`, PNG/raw sizes, and the
# transfer-only time of the same PNG bytes via `exec-out cat`). Run from the repo root with a release build:
#   SERIAL=<serial> PORT=<port> OUT=bench/results/<label>/<ts>-screencap ROUNDS=8 RUNS=6 bench/probes/signoff/screencap.sh
#   FLOORS_ONLY=1   skip the cmp and the interleaved timing; run only the device-side floors (section 3)
# Device writes: only /data/local/tmp/adb2-bench (removed at the end). PNGs are never saved (they show the screen): only
# byte counts and sha256. Keep the screen on and static (e.g. Settings); the status-bar clock can change between captures,
# so an adb2-vs-stock mismatch counts only when the two bracketing stock captures agree with each other.
set -uo pipefail
: "${SERIAL:?}" "${PORT:?}" "${OUT:?}"
[ "$PORT" = 5037 ] && { echo "refusing 5037" >&2; exit 2; }
export ANDROID_ADB_SERVER_PORT=$PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
ROUNDS=${ROUNDS:-8}; RUNS=${RUNS:-6}; FLOOR_N=${FLOOR_N:-15}
STOCK=adb; ADB2=target/release/adb2; T=/data/local/tmp/adb2-bench
[ -x "$ADB2" ] || { echo "run from the repo root with a release build" >&2; exit 2; }
mkdir -p "$OUT"; TMP=$(mktemp -d)
R="$STOCK -s $SERIAL"
ld() { sysctl -n vm.loadavg | awk '{print $2}'; }
scr() { $R shell 'dumpsys power | grep -m1 mWakefulness=; dumpsys window | grep -m1 mCurrentFocus | sed "s/.*u0 //; s/}.*//"; dumpsys window | grep -m1 -o "isKeyguardShowing=[a-z]*"' | tr -d '\r' | tr -s ' \n' ' '; }
{ echo "date: $(date -u +%FT%TZ)"; echo "serial: $SERIAL"; "$STOCK" version | head -2
  echo "stock-sha256: $(shasum -a 256 "$(command -v $STOCK)" | cut -d' ' -f1)"; echo "adb2-sha256: $(shasum -a 256 "$ADB2" | cut -d' ' -f1)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"; echo "screen-before: $(scr)"; } > "$OUT/env.txt"

if [ -z "${FLOORS_ONLY:-}" ]; then
# ---- 1. byte cmp: stock, adb2, stock back to back; adb2 counts only when stock1 == stock2 ----
: >"$OUT/cmp.txt"; ok=0; bad=0; tries=0
while [ $tries -lt 12 ] && [ $((ok + bad)) -lt 5 ]; do
  tries=$((tries + 1))
  [ "$(date +%S)" -ge 55 ] && sleep 8   # stay away from a minute boundary (status-bar clock)
  : >"$TMP/via"
  $STOCK -s "$SERIAL" exec-out screencap -p >"$TMP/s1.png" 2>"$TMP/s1.err"; e1=$?
  ADB2_VIA_LOG=$TMP/via $ADB2 -s "$SERIAL" exec-out screencap -p >"$TMP/a.png" 2>"$TMP/a.err"; ea=$?
  $STOCK -s "$SERIAL" exec-out screencap -p >"$TMP/s2.png" 2>"$TMP/s2.err"; e2=$?
  h() { shasum -a 256 "$1" | cut -c1-16; }; sz() { wc -c <"$1" | tr -d ' '; }
  if cmp -s "$TMP/s1.png" "$TMP/s2.png"; then
    if cmp -s "$TMP/s1.png" "$TMP/a.png" && cmp -s "$TMP/s1.err" "$TMP/a.err" && [ $e1 = $ea ]; then v=IDENTICAL; ok=$((ok + 1)); else v=DIFF; bad=$((bad + 1)); fi
  else v="stock-unstable(skip)"; fi
  printf 'try %-2s stock1 %s B %s | adb2 %s B %s exit=%s via=%s | stock2 %s B %s | %s\n' $tries "$(sz $TMP/s1.png)" "$(h $TMP/s1.png)" \
    "$(sz $TMP/a.png)" "$(h $TMP/a.png)" $ea "$(sort -u $TMP/via | tr '\n' ' ')" "$(sz $TMP/s2.png)" "$(h $TMP/s2.png)" "$v" >>"$OUT/cmp.txt"
done
echo "png cmp adb2 vs stock (stable pairs only): identical $ok, different $bad, tries $tries" | tee -a "$OUT/cmp.txt"
PNG_HDR=$(head -c 8 "$TMP/a.png" | xxd -p); echo "adb2 png header: $PNG_HDR" >>"$OUT/cmp.txt"

# ---- 2. interleaved timing: ROUNDS hyperfine calls, order alternated per round; output read through a pipe ----
: >"$OUT/load.txt"
for r in $(seq "$ROUNDS"); do
  echo "round $r start $(date +%T) load1=$(ld) rustc=$(pgrep -x rustc | wc -l | tr -d ' ')" >>"$OUT/load.txt"
  V=( "$STOCK -s $SERIAL exec-out screencap -p" "$ADB2 -s $SERIAL exec-out screencap -p" )
  [ $((r % 2)) = 0 ] && V=( "${V[1]}" "${V[0]}" )
  hyperfine -N --output=pipe -w 1 -r "$RUNS" --export-json "$OUT/screencap.r$r.json" "${V[@]}" >>"$OUT/hyperfine.log" 2>&1
  echo "round $r end   $(date +%T) load1=$(ld) rustc=$(pgrep -x rustc | wc -l | tr -d ' ')" >>"$OUT/load.txt"
done

fi
# ---- 3. device-side floors (stock adb; on-device clock, so host and USB are excluded) ----
$R shell "rm -rf $T; mkdir -p $T"
dev_ms() { # device-side wall ms of a shell command, FLOOR_N samples -> file
  local name=$1 cmd=$2; : >"$OUT/floor_$name.txt"
  for i in $(seq "$FLOOR_N"); do
    $R shell "a=\$(date +%s%N); $cmd; b=\$(date +%s%N); echo \$(( (b - a) / 1000000 ))" | tr -d '\r' >>"$OUT/floor_$name.txt"
  done; }
dev_ms noop ':'   # calibration: cost of the two `date` execs around nothing
dev_ms png_devnull 'screencap -p >/dev/null'
dev_ms raw_devnull 'screencap >/dev/null'
# mksh `time` (no extra exec in the measured span): FLOOR_N samples each, raw lines kept
: >"$OUT/floor_time_builtin.txt"
for i in $(seq "$FLOOR_N"); do echo "png $($R shell 'time screencap -p >/dev/null' 2>&1 | tr -d '\r' | grep real)" >>"$OUT/floor_time_builtin.txt"; done
for i in $(seq "$FLOOR_N"); do echo "raw $($R shell 'time screencap >/dev/null' 2>&1 | tr -d '\r' | grep real)" >>"$OUT/floor_time_builtin.txt"; done
PNG_B=$($R shell 'screencap -p | wc -c' | tr -d '\r '); RAW_B=$($R shell 'screencap | wc -c' | tr -d '\r ')
$R shell "screencap -p > $T/s.png"; FILE_B=$($R shell "wc -c < $T/s.png" | tr -d '\r ')
hyperfine -N --output=pipe -w 1 -r 10 --export-json "$OUT/transfer_cat_png.json" "$STOCK -s $SERIAL exec-out cat $T/s.png" >>"$OUT/hyperfine.log" 2>&1
$R shell "rm -rf $T"
echo "png-bytes: $PNG_B raw-bytes: $RAW_B png-file-bytes: $FILE_B" >"$OUT/sizes.txt"
echo "screen-after: $(scr)" >>"$OUT/env.txt"
python3 -I bench/probes/signoff/summarize_screencap.py "$OUT" | tee "$OUT/SUMMARY.md"
rm -rf "$TMP"
