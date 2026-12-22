#!/usr/bin/env bash
# #73 slice 3: `shell` option clusters around -x / -T / -t, stock adb against adb2, stdin from
# /dev/null (no terminal), byte for byte (cmp on stdout, stderr and the exit status).
#   PORT=51xx SERIAL=... [ADB2=target/release/adb2] [ADB=adb] [OUT=dir] bench/probes/ui-find/shell-x-diff.sh
set -u
: "${PORT:?}" "${SERIAL:?}"
case $PORT in ''|*[!0-9]*) echo "PORT must be a number" >&2; exit 2 ;; esac
[ $((10#$PORT)) -eq 5037 ] && exit 2
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
ADB2=${ADB2:-$ROOT/target/release/adb2}; ADB=${ADB:-adb}
OUT=${OUT:-$ROOT/bench/results/ui-find/$(date +%Y%m%d-%H%M%S)-shell-x}
mkdir -p "$OUT"
export ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0 ADB2_STATE_DIR=$(mktemp -d)
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
trap 'rm -rf "$ADB2_STATE_DIR"' EXIT
FAILS=0; i=0
while IFS= read -r line; do
  i=$((i+1)); read -r -a args <<< "$line"
  $ADB -s "$SERIAL" shell "${args[@]}" </dev/null >"$OUT/$i.stock.out" 2>"$OUT/$i.stock.err"; echo $? >"$OUT/$i.stock.rc"
  "$ADB2" -s "$SERIAL" shell "${args[@]}" </dev/null >"$OUT/$i.adb2.out" 2>"$OUT/$i.adb2.err"; echo $? >"$OUT/$i.adb2.rc"
  r=SAME; for k in out err rc; do cmp -s "$OUT/$i.stock.$k" "$OUT/$i.adb2.$k" || { r="DIFF($k)"; FAILS=$((FAILS+1)); }; done
  echo "$r shell $line   rc=$(cat "$OUT/$i.stock.rc")  $(head -c 60 "$OUT/$i.stock.err" | tr '\n' ' ')$(head -c 20 "$OUT/$i.stock.out")" | tee -a "$OUT/summary.txt"
done <<'CASES'
-xTt
-x -T -t
-xT -t
-xT
-xTtt echo hi
-xTt echo hi
-nxTt echo hi
-Tx echo hi
-xt echo hi
-x echo hi
-T echo hi
CASES
echo "DIFFS=$FAILS" | tee -a "$OUT/summary.txt"
exit $((FAILS>0))
