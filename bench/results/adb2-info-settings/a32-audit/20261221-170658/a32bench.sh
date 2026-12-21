#!/usr/bin/env bash
# A32 audit of PR #137 (adb2 info / settings get). Every adb/adb2 call passes -P $PORT explicitly.
# Order: stock-a, native-a, stock-b, native-b, default, stock-c (drift gate across all stock runs).
set -uo pipefail
PORT=5146; S=RF8R50RWC5H
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_VIA_LOG ADB2_STOCK_ADB
export ADB_USB=0 ANDROID_ADB_SERVER_PORT=$PORT
cd "$(git rev-parse --show-toplevel)"
BIN=target/release/adb2
RI=${RUNS_INFO:-60}; RG=${RUNS_GET:-300}
OUT=bench/results/adb2-info-settings/a32-audit/$(date +%Y%m%d-%H%M%S); mkdir -p "$OUT"/{stock-a,native-a,stock-b,native-b,default,stock-c,equality}
A="adb -P $PORT -s $S"; B="$BIN -P $PORT -s $S"
{ echo "date: $(date -u +%FT%TZ)"; echo "git: $(git rev-parse HEAD)"; echo "serial: $S transport: USB 2 (SM_A325F, devices -l: usb:2-1) adb server port: $PORT"
  adb -P $PORT version | head -2
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"
  echo "runs: info $RI, settings get $RG; load gate: load1 < 8 and no rustc before every hyperfine"
  file $BIN | sed 's|.*/target|target|'; } > "$OUT/env.txt"
# recipe: record the commands the stock route runs
LOG=$(mktemp); W=$(mktemp); printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> %s\nexec adb "$@"\n' "$LOG" > "$W"; chmod +x "$W"
ADB2_STOCK_ADB=$W $B --json --via stock info > "$OUT/equality/info-stock-recorded.json"
cp "$LOG" "$OUT/equality/recipe-raw-args.txt"
CMDS=$OUT/recipe-commands.txt; sed -E "s/^(-P $PORT )?-s $S (-P $PORT )?shell -n //" "$LOG" > "$CMDS"; rm -f "$LOG" "$W"
[ "$(wc -l < "$CMDS" | tr -d ' ')" = 13 ] || { echo "expected 13 recipe commands" >&2; cat "$CMDS"; exit 4; }
grep -q -- '-P' "$CMDS" && { echo "-P leaked into commands" >&2; exit 4; }
LOOP=$OUT/stock-recipe.sh
printf '#!/bin/sh\ncd "$(dirname "$0")" || exit 1\nwhile IFS= read -r c; do adb -P %s -s %s shell -n "$c" >/dev/null; done < %s\n' "$PORT" "$S" "recipe-commands.txt" > "$LOOP"; chmod +x "$LOOP"
# ---- equality ----
E=$OUT/equality; L=$(mktemp)
stable() { python3 -I -c 'import json,sys; i=json.load(sys.stdin)["info"]; [i.pop(k,None) for k in ("uptime_s","data_free_kb")]; print(json.dumps(i,sort_keys=True,indent=1))'; }
ADB2_VIA_LOG=$L $B --json --via native info > $E/info-native.json; echo "native route log: $(cat $L)" > $E/routes.txt
: > $L; $B --json --via stock info > $E/info-stock.json
: > $L; ADB2_VIA_LOG=$L $B --json info > $E/info-default.json; echo "default route log: $(cat $L)" >> $E/routes.txt
: > $L; ADB2_VIA_LOG=$L $B settings get global adb_enabled >/dev/null; echo "default settings-get route log: $(cat $L)" >> $E/routes.txt
: > $L; ADB2_VIA_LOG=$L $B --via native settings get global adb_enabled >/dev/null; echo "native settings-get route log: $(cat $L)" >> $E/routes.txt
for k in native stock default; do stable < $E/info-$k.json > $E/info-$k.stable; done
{ cmp $E/info-native.stable $E/info-stock.stable && echo "info native==stock (stable fields, excl uptime_s,data_free_kb): OK"
  cmp $E/info-native.stable $E/info-default.stable && echo "info native==default: OK"; } >> $E/cmp.txt 2>&1
# plain-mode info too (text) native vs stock minus volatile lines
$B --via native info > $E/info-native.txt; $B --via stock info > $E/info-stock.txt
diff $E/info-native.txt $E/info-stock.txt > $E/info-text.diff; echo "plain info native vs stock diff lines: $(grep -c '^[<>]' $E/info-text.diff) (see info-text.diff)" >> $E/cmp.txt
# settings get: set keys, unset key, system and secure namespaces
for nk in "global adb_enabled" "global development_settings_enabled" "secure default_input_method" "system screen_brightness" "global adb2_audit_no_such_key"; do
  set -- $nk; ns=$1; key=$2
  st=$($A shell -n settings get $ns $key | tr -d '\r')
  nv=$($B --via native settings get $ns $key); sv=$($B --via stock settings get $ns $key); dv=$($B settings get $ns $key)
  nj=$($B --json --via native settings get $ns $key | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["values"])')
  sj=$($B --json --via stock settings get $ns $key | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["values"])')
  printf '%s %s | stock-adb=%q native=%q via-stock=%q default=%q | json native=%s json stock=%s\n' $ns $key "$st" "$nv" "$sv" "$dv" "$nj" "$sj" >> $E/settings.txt
  { [ "$st" = "$nv" ] && [ "$nv" = "$sv" ] && [ "$sv" = "$dv" ] && [ "$nj" = "$sj" ] && echo "settings get $ns $key: OK" || echo "settings get $ns $key: DIFF"; } >> $E/cmp.txt
done
$A shell -n settings get global adb_enabled > $E/sg-stock.bytes; $B --via native settings get global adb_enabled > $E/sg-native.bytes
cmp $E/sg-stock.bytes $E/sg-native.bytes >> $E/cmp.txt 2>&1 && echo "settings get global adb_enabled raw bytes stock adb vs native: identical" >> $E/cmp.txt || echo "raw bytes differ (see sg-*.bytes)" >> $E/cmp.txt
rm -f $L
# ---- timing ----
waitload() { while :; do pgrep -x rustc >/dev/null && { sleep 20; continue; }; l=$(sysctl -n vm.loadavg | awk '{print $2}'); awk -v l=$l 'BEGIN{exit !(l<8)}' && return; sleep 20; done; }
hf() { # dir name args...
  local d=$1 n=$2; shift 2; waitload; echo "start $d/$n: $(date +%T) load $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
  hyperfine "$@" --export-json "$OUT/$d/$n.json" >> "$OUT/hyperfine.log" 2>&1 || echo "hyperfine failed $d/$n" >> "$OUT/FAILED"
  echo "end $d/$n: $(date +%T) load $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"; }
run() { # dir kind
  case $2 in
   stock) hf $1 info -w 3 -r $RI "$OUT/stock-recipe.sh"
          hf $1 settings_get -N -w 5 -r $RG "$A shell -n settings get global adb_enabled";;
   default) hf $1 info -N -w 3 -r $RI "$B info"
          hf $1 settings_get -N -w 5 -r $RG "$B settings get global adb_enabled";;
   *)     hf $1 info -N -w 3 -r $RI "$B --via $2 info"
          hf $1 settings_get -N -w 5 -r $RG "$B --via $2 settings get global adb_enabled";;
  esac
}
run stock-a stock; run native-a native; run stock-b stock; run native-b native; run default default; run stock-c stock
echo "last 5146 call: $(date '+%F %T %Z')" >> "$OUT/env.txt"
echo "results: $OUT"
