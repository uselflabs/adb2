#!/usr/bin/env bash
# Auditor extra (PR #137): the DEFAULT route (no --via) vs the probe's stock recipe, same session.
# Order: default, stock-c (drift gate against the probe's stock-a/stock-b). Usage: S= PORT= BIN= OUT= default_route.sh
set -uo pipefail
export ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_VIA_LOG ADB2_STOCK_ADB
mkdir -p "$OUT"/{default,stock-c}
L=$(mktemp); ADB2_VIA_LOG=$L "$BIN" -s $S info >/dev/null; echo "default info via: $(cat $L)" >> "$OUT/env-default.txt"; : > $L
ADB2_VIA_LOG=$L "$BIN" -s $S settings get global adb_enabled >/dev/null; echo "default settings get via: $(cat $L)" >> "$OUT/env-default.txt"; rm -f $L
waitload() { while :; do pgrep -x rustc >/dev/null && { sleep 15; continue; }; l=$(sysctl -n vm.loadavg | awk '{print $2}'); awk -v l=$l 'BEGIN{exit !(l<8)}' && return; sleep 20; done; }
waitload
hyperfine -N -w 3 -r 30 --export-json "$OUT/default/info.json" "$BIN -s $S info" >> "$OUT/hyperfine-default.log" 2>&1
hyperfine -N -w 5 -r 60 --export-json "$OUT/default/settings_get.json" "$BIN -s $S settings get global adb_enabled" >> "$OUT/hyperfine-default.log" 2>&1
echo "load after default: $(sysctl -n vm.loadavg)" >> "$OUT/env-default.txt"
waitload
hyperfine -w 3 -r 30 --export-json "$OUT/stock-c/info.json" "$OUT/stock-recipe.sh" >> "$OUT/hyperfine-default.log" 2>&1
hyperfine -N -w 5 -r 60 --export-json "$OUT/stock-c/settings_get.json" "adb -s $S shell -n settings get global adb_enabled" >> "$OUT/hyperfine-default.log" 2>&1
echo "load after stock-c: $(sysctl -n vm.loadavg)" >> "$OUT/env-default.txt"
