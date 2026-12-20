#!/usr/bin/env bash
# Phase 1 sign-off extra probes (#6): byte-level cmp of adb2 vs stock adb (stdout, stderr, exit code), then interleaved
# timing of the native devices / exec-out / shell paths, the passthrough overhead (#28) and the cost of a --timeout that
# is set but never reached (#31: native path, and passthrough's spawn+wait instead of exec).
# Run from the repo root (paths in the output stay repo-relative):
#   SERIAL=emulator-5574 PORT=5157 OUT=bench/results/phase1-signoff/<ts>-emulator ROUNDS=8 RUNS=15 bench/probes/signoff/extra.sh
# adb2 is target/release/adb2, stock is `adb` on PATH. No device writes. Device output is never saved: only byte counts
# and the cmp verdict. For a phone, replace the serial in $OUT afterwards (sed), as for bench/run.sh results.
set -uo pipefail
: "${SERIAL:?}" "${PORT:?}" "${OUT:?}"
[ "$PORT" = 5037 ] && { echo "refusing 5037" >&2; exit 2; }
export ANDROID_ADB_SERVER_PORT=$PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
ROUNDS=${ROUNDS:-8}; RUNS=${RUNS:-15}
STOCK=adb; ADB2=target/release/adb2
[ -x "$ADB2" ] || { echo "run from the repo root with a release build" >&2; exit 2; }
mkdir -p "$OUT"; TMP=$(mktemp -d)
ld() { sysctl -n vm.loadavg | awk '{print $2}'; }
{ echo "date: $(date -u +%FT%TZ)"; echo "serial: $SERIAL"; "$STOCK" version | head -2
  echo "stock-sha256: $(shasum -a 256 "$(command -v $STOCK)" | cut -d' ' -f1)"; echo "adb2-sha256: $(shasum -a 256 "$ADB2" | cut -d' ' -f1)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"; } > "$OUT/env.txt"

# ---- 1. byte comparison: stdout, stderr and exit code, adb2 [PRE...] ARGS vs stock ARGS ----
cmpcase() { # name, adb2-only prefix (e.g. "--timeout 60000" or ""), args...
  local n=$1 pre=$2; shift 2
  "$STOCK" "$@" >"$TMP/s.out" 2>"$TMP/s.err" </dev/null; local se=$?
  : >"$TMP/via"; ADB2_VIA_LOG=$TMP/via "$ADB2" $pre "$@" >"$TMP/a.out" 2>"$TMP/a.err" </dev/null; local ae=$?
  local o e x v
  cmp -s "$TMP/s.out" "$TMP/a.out" && o=IDENTICAL || o=DIFF
  cmp -s "$TMP/s.err" "$TMP/a.err" && e=IDENTICAL || e=DIFF
  [ $se = $ae ] && x="exit=$se" || x="EXIT-DIFF stock=$se adb2=$ae"
  v=$(sort -u "$TMP/via" | tr '\n' ' ')
  printf '%-20s stdout %-9s (%s B)  stderr %-9s (%s B)  %-8s via: %-10s %s\n' "$n" $o "$(wc -c <"$TMP/s.out" | tr -d ' ')" \
    $e "$(wc -c <"$TMP/s.err" | tr -d ' ')" "$x" "${v:-none}" "${pre:+[adb2 $pre]}" >>"$OUT/cmp.txt"
}
: >"$OUT/cmp.txt"
NONCE=$RANDOM$RANDOM$RANDOM
for pre in "" "--timeout 60000"; do
  cmpcase devices         "$pre" devices
  cmpcase devices-l       "$pre" devices -l
  cmpcase shell-true      "$pre" -s "$SERIAL" shell true
  cmpcase shell-nonce     "$pre" -s "$SERIAL" shell "echo $NONCE"
  cmpcase shell-getprop   "$pre" -s "$SERIAL" shell getprop ro.build.version.sdk
  cmpcase shell-exit3     "$pre" -s "$SERIAL" shell 'exit 3'
  cmpcase shell-stderr    "$pre" -s "$SERIAL" shell 'echo out; echo err >&2; exit 5'
  cmpcase shell-nonl      "$pre" -s "$SERIAL" shell 'printf "a\nb"'
  cmpcase shell-pm-list   "$pre" -s "$SERIAL" shell pm list packages
  cmpcase shell-seq       "$pre" -s "$SERIAL" shell 'seq 1 400000'
  cmpcase execout-true    "$pre" -s "$SERIAL" exec-out true
  cmpcase execout-nonce   "$pre" -s "$SERIAL" exec-out "echo $NONCE"
  cmpcase execout-crlf    "$pre" -s "$SERIAL" exec-out 'printf "a\r\nb\n"'
  cmpcase execout-seq     "$pre" -s "$SERIAL" exec-out 'seq 1 400000'
  cmpcase execout-bin-1M  "$pre" -s "$SERIAL" exec-out 'head -c 1048576 /dev/zero | tr "\0" "\377"'
  cmpcase execout-exit3   "$pre" -s "$SERIAL" exec-out 'echo x; exit 3'
  cmpcase version         "$pre" version
  cmpcase get-state       "$pre" -s "$SERIAL" get-state
done
echo "cmp identical (stdout+stderr+exit): $(grep -c 'stdout IDENTICAL .*stderr IDENTICAL .*exit=' "$OUT/cmp.txt") / $(wc -l <"$OUT/cmp.txt" | tr -d ' ')" | tee -a "$OUT/cmp.txt"

# ---- 2. interleaved timing ----
# Six triples (the last one is a 16 MiB exec-out, i.e. the raw stream path that screencap uses) (stock, adb2, adb2 --timeout 60000). ROUNDS short hyperfine calls per triple, the order inside each triple
# rotated every round and the triples visited in a rotated order, so slow drift hits every variant alike.
T=( "devices" "-s $SERIAL exec-out true" "-s $SERIAL shell true" "version" "-s $SERIAL get-state" "-s $SERIAL exec-out 'head -c 16777216 /dev/zero'" )
NAMES=( devices exec_out_true shell_true version get_state exec_out_16M )
: >"$OUT/load.txt"
for r in $(seq "$ROUNDS"); do
  echo "round $r start $(date +%T) load1=$(ld) rustc=$(pgrep -x rustc | wc -l | tr -d ' ')" >>"$OUT/load.txt"
  for j in 0 1 2 3 4 5; do
    t=$(( (j + r) % 6 )); a=${T[$t]}
    V=( "$STOCK $a" "$ADB2 $a" "$ADB2 --timeout 60000 $a" ); k=$(( r % 3 )); ORD=( "${V[@]:$k}" "${V[@]:0:$k}" )
    hyperfine -N -w 3 -r "$RUNS" --export-json "$OUT/${NAMES[$t]}.r$r.json" "${ORD[@]}" >>"$OUT/hyperfine.log" 2>&1
  done
  echo "round $r end   $(date +%T) load1=$(ld) rustc=$(pgrep -x rustc | wc -l | tr -d ' ')" >>"$OUT/load.txt"
done
python3 -I bench/probes/signoff/summarize_extra.py "$OUT" | tee "$OUT/SUMMARY.md"
rm -rf "$TMP"
