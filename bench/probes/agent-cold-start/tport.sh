#!/usr/bin/env bash
# Host-cache probe: time a cached ro.* property answered after one host-only host:tport request
# (tportcache hit) against stock and against the miss path, then reboot the device and check that the
# transport id changes (cache must miss after a reboot). Env: ACS_PORT, ACS_SERIAL, RUNS (default 30),
# REBOOT=1 to do the reboot check (reboots the emulator!). Output under results/agent-cold-start/tport-<ts>/.
set -euo pipefail
cd "$(dirname "$0")"
: "${ACS_PORT:?}" "${ACS_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$ACS_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
P=$ACS_PORT; SR=$ACS_SERIAL; RUNS=${RUNS:-30}; PROP=ro.build.id
WAIT_MAX=${WAIT_MAX:-900}; load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
waited=0; while { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && [ $waited -lt "$WAIT_MAX" ]; do sleep 15; waited=$((waited+15)); done
gate=met; { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && gate="NOT MET after ${WAIT_MAX}s (indicative only)"
R=../../results/agent-cold-start/tport-$(date +%Y%m%d-%H%M%S); mkdir -p "$R"
{ echo "date: $(date -u +%FT%TZ)"; echo "quiet gate (load1<5, no rustc): $gate (waited ${waited}s)"; echo "loadavg_start: $(sysctl -n vm.loadavg)"; echo "rustc_running: $(pgrep -x rustc | wc -l | tr -d ' ')"; } > "$R/env.txt"
want=$(adb -s $SR shell getprop $PROP); rm -f out/tport.cache
m=$(out/tportcache $P $SR out/tport.cache $PROP); h=$(out/tportcache $P $SR out/tport.cache $PROP)
[ "$m" = "$want" ] && [ "$h" = "$want" ] || { echo "VERIFY FAIL miss=[$m] hit=[$h]" | tee "$R/verify.txt"; exit 1; }
echo "verify ok miss and hit equal stock" > "$R/verify.txt"
hyperfine -N --style none -w 3 -r "$RUNS" --export-json "$R/hyperfine.json" \
  -n stock_shell_getprop "adb -s $SR shell getprop $PROP" \
  -n tportcache_hit "out/tportcache $P $SR out/tport.cache $PROP" >/dev/null
hyperfine -N --style none -w 3 -r "$RUNS" --prepare "rm -f out/miss.cache" --export-json "$R/hyperfine-miss.json" \
  -n tportcache_miss "out/tportcache $P $SR out/miss.cache $PROP" >/dev/null
echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$R/env.txt"
python3 -I - "$R/hyperfine.json" <<'PY' | tee "$R/summary.md"
import json,statistics,sys
rs=json.load(open(sys.argv[1]))["results"]+json.load(open(sys.argv[1].replace(".json","-miss.json")))["results"]; med={r["name"]:statistics.median(m["time_wall_clock"]["value"] for m in r["measurements"]) for r in rs}
print("| mechanism | median (ms) | stock / x |\n|---|---:|---:|")
for k,v in med.items(): print(f"| {k} | {v*1000:.2f} | {med['stock_shell_getprop']/v:.2f}x |")
PY
if [ "${REBOOT:-0}" = 1 ]; then
  t1=$(cut -d' ' -f1 out/tport.cache); adb -s $SR reboot; adb -s $SR wait-for-device
  until [ "$(adb -s $SR shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do sleep 2; done
  v=$(out/tportcache $P $SR out/tport.cache $PROP); t2=$(cut -d' ' -f1 out/tport.cache)
  echo "reboot: transport id before=$t1 after=$t2 value_after=[$v] $([ "$t1" != "$t2" ] && echo PASS-id-changed || echo FAIL-id-same)" | tee -a "$R/verify.txt"
fi
