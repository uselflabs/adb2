#!/usr/bin/env bash
# Stall repro for a 16 MiB `exec-out` stream: N alternating stock / adb2 runs (no --timeout on either), each under a
# 30 s watchdog (perl alarm -> SIGALRM). Records per run: tool, exit code, bytes received, wall ms. A run that hits the
# watchdog is a stall. Device output is /dev/zero bytes only. Run from the repo root:
#   SERIAL=<serial> PORT=<port> OUT=<dir> N=60 bench/probes/signoff/stall_repro.sh
set -uo pipefail
: "${SERIAL:?}" "${PORT:?}" "${OUT:?}"
[ "$PORT" = 5037 ] && exit 2
export ANDROID_ADB_SERVER_PORT=$PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
N=${N:-60}; mkdir -p "$OUT"; : >"$OUT/runs.txt"
for i in $(seq "$N"); do
  for tool in adb target/release/adb2; do
    [ $((i % 2)) = 0 ] && tool=$([ "$tool" = adb ] && echo target/release/adb2 || echo adb)
    a=$(python3 -c 'import time; print(time.monotonic_ns())')
    b=$(perl -e 'alarm 30; exec @ARGV' $tool -s "$SERIAL" exec-out 'head -c 16777216 /dev/zero' </dev/null | wc -c | tr -d ' '); e=${PIPESTATUS[0]}
    z=$(python3 -c 'import time; print(time.monotonic_ns())')
    echo "$i $(basename $tool) exit=$e bytes=$b ms=$(( (z - a) / 1000000 ))" >>"$OUT/runs.txt"
  done
done
for t in adb adb2; do echo "$t: runs $(grep -c " $t " "$OUT/runs.txt"), complete $(grep " $t " "$OUT/runs.txt" | grep -c 'exit=0 bytes=16777216'), stalled/failed $(grep " $t " "$OUT/runs.txt" | grep -vc 'exit=0 bytes=16777216')"; done | tee "$OUT/SUMMARY.md"
