#!/usr/bin/env bash
# Same-session timing of `adb2 info` and `adb2 settings get` (release build, hyperfine) against the
# stock recipe they replace: one `adb shell -n '<command>'` per fact (13 for info, 1 per key).
# Runs: stock-a (plain adb loop), adb2 --via native, stock-b (same loop again, the drift gate).
#   ADB_BENCH_SERIAL=emulator-5574 ADB_BENCH_PORT=5138 LABEL=emulator bench/probes/info_settings_bench.sh
# Result: bench/results/adb2-info-settings/<LABEL>/<ts>/{stock-a,native,stock-b}/*.json (names match
# bench/run.sh, so bench/compare.py works). Read-only on the device: never `settings put`.
set -uo pipefail
: "${ADB_BENCH_SERIAL:?}"; PORT="${ADB_BENCH_PORT:?}"; LABEL="${LABEL:?}"
[ "$PORT" != 5037 ] && [ "$PORT" -ge 5130 ] && [ "$PORT" -le 5199 ] || { echo "port must be 5130-5199" >&2; exit 2; }
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_VIA_LOG ADB2_STOCK_ADB
export ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0
cd "$(cd "$(dirname "$0")/../.." && pwd)"
pgrep -x rustc >/dev/null && { echo "rustc is running: timings would be polluted" >&2; exit 3; }
S=$ADB_BENCH_SERIAL; BIN=${ADB_BIN:-target/release/adb2}
MAXLOAD=${BENCH_MAX_LOAD:-8}
OUT=bench/results/adb2-info-settings/$LABEL/$(date +%Y%m%d-%H%M%S); mkdir -p "$OUT"/{stock-a,native,stock-b}
case $S in emulator-*) T="emulator TCP";; *) T="USB (A32, adb server on port $PORT)";; esac
{ echo "date: $(date -u +%FT%TZ)"; echo "git: $(git rev-parse HEAD)"; echo "serial: $S transport: $T port: $PORT"
  adb version | head -2; echo "android: $(adb -s $S shell getprop ro.build.version.release)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"
  echo "uptime: $(adb -s $S shell cat /proc/uptime | cut -d' ' -f1)s"; } > "$OUT/env.txt"
# the 13 recipe commands, recorded from the real stock route so the loop is the same recipe
LOG=$(mktemp); W=$(mktemp); printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> %s\nexec adb "$@"\n' "$LOG" > "$W"; chmod +x "$W"
ADB2_STOCK_ADB=$W "$BIN" -s $S --json --via stock info >/dev/null
CMDS=$OUT/recipe-commands.txt; sed "s/^-s $S shell -n //" "$LOG" > "$CMDS"; rm -f "$LOG" "$W"
[ "$(wc -l < "$CMDS" | tr -d " ")" = 13 ] || { echo "expected 13 recipe commands" >&2; exit 4; }
LOOP=$OUT/stock-recipe.sh
printf '#!/bin/sh\nwhile IFS= read -r c; do adb -s %s shell -n "$c" >/dev/null; done < %s\n' "$S" "$CMDS" > "$LOOP"; chmod +x "$LOOP"
# verification: native serves it, and the same facts come back (uptime and free space move, so compare the stable ones)
L=$(mktemp)
stable() { python3 -I -c 'import json,sys; i=json.load(sys.stdin)["info"]; [i.pop(k) for k in ("uptime_s","data_free_kb","battery","foreground")]; print(sorted(i.items()))'; }
n=$(ADB2_VIA_LOG=$L "$BIN" -s $S --json --via native info | stable); [ "$(cat $L)" = native ] || { echo "not native" >&2; exit 5; }
s=$("$BIN" -s $S --json --via stock info | stable); [ "$n" = "$s" ] || { echo "native and stock info differ: $n vs $s" >&2; exit 6; }
gn=$("$BIN" -s $S --json --via native settings get global adb_enabled | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["values"])')
gs=$(adb -s $S shell -n settings get global adb_enabled | tr -d '\r'); [ "$gn" = "{'adb_enabled': '$gs'}" ] || { echo "settings get differs: $gn vs $gs" >&2; exit 7; }
rm -f "$L"
waitload() { while :; do l=$(sysctl -n vm.loadavg | awk '{print $2}'); awk -v l=$l -v m=$MAXLOAD 'BEGIN{exit !(l<m)}' && return; sleep 20; done; }
run() { # dir kind
  waitload
  case $2 in
   stock) hyperfine -w 3 -r ${RUNS_INFO:-30} --export-json "$OUT/$1/info.json" "$LOOP" >> "$OUT/hyperfine.log" 2>&1
          hyperfine -N -w 5 -r ${RUNS_GET:-60} --export-json "$OUT/$1/settings_get.json" "adb -s $S shell -n settings get global adb_enabled" >> "$OUT/hyperfine.log" 2>&1;;
   *)     hyperfine -N -w 3 -r ${RUNS_INFO:-30} --export-json "$OUT/$1/info.json" "$BIN -s $S --via $2 info" >> "$OUT/hyperfine.log" 2>&1
          hyperfine -N -w 5 -r ${RUNS_GET:-60} --export-json "$OUT/$1/settings_get.json" "$BIN -s $S --via $2 settings get global adb_enabled" >> "$OUT/hyperfine.log" 2>&1;;
  esac || echo "hyperfine failed $1" >> "$OUT/FAILED"
  echo "load after $1: $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
}
run stock-a stock; run native native; run stock-b stock
echo "## stock-a vs stock-b (drift)"; python3 -I bench/compare.py "$OUT/stock-a" "$OUT/stock-b" --max-drift 15
echo; echo "## stock-a vs adb2 --via native"; python3 -I bench/compare.py "$OUT/stock-a" "$OUT/native"
echo "results: $OUT"
