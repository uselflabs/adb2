#!/usr/bin/env bash
# Time one-shot "get one property" from a NEW host process, per mechanism, against stock adb in the
# same session. Every command's stdout is first compared with stock `adb shell getprop`; a mismatch
# aborts. Results: bench/results/agent-cold-start/<label>-<ts>/ (hyperfine JSON per round).
#
# Env: ACS_PORT (private adb server port), ACS_SERIAL (device serial; use LABEL=usb-phone for a phone), ROUNDS (default 8), RUNS (per
#      command per round, default 10), PROP (default ro.build.id), LABEL (default emulator),
#      WAIT_MAX (seconds to wait for load1 < 5 and no rustc, default 900; then runs anyway and says so).
# Needs: ./build.sh, out/adb2 + out/adb2-agent-aarch64-linux-android (release builds), and
#        ./setup-device.sh. All paths in commands are relative to this directory (no home paths in JSON).
set -euo pipefail
cd "$(dirname "$0")"
: "${ACS_PORT:?}" "${ACS_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$ACS_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
ROUNDS=${ROUNDS:-8}; RUNS=${RUNS:-10}; PROP=${PROP:-ro.build.id}; LABEL=${LABEL:-emulator}; WAIT_MAX=${WAIT_MAX:-900}
D=/data/local/tmp/acs; H=out/hostcli; P=$ACS_PORT; SR=$ACS_SERIAL
AGENT=/data/local/tmp/adb2-agent-$(shasum -a 256 out/adb2-agent-aarch64-linux-android | cut -c1-12)
TS=$(date +%Y%m%d-%H%M%S); R=../../results/agent-cold-start/$LABEL-$TS; mkdir -p "$R"
load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
waited=0; while { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && [ $waited -lt "$WAIT_MAX" ]; do sleep 15; waited=$((waited+15)); done
gate=met; { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && gate="NOT MET after ${WAIT_MAX}s (absolute ms inflated; use ratios)"
declare -a NAMES CMDS
add() { NAMES+=("$1"); CMDS+=("$2"); }
add stock_shell_getprop      "adb -s $SR shell getprop $PROP"
add adb2_shell_getprop       "out/adb2 -s $SR shell getprop $PROP"
add adb2_agent_cold_today    "out/adb2 agent getprop -s $SR $PROP"
add exec_getprop             "$H $P $SR exec 'getprop $PROP'"
add exec_tiny_binary         "$H $P $SR exec '$D/oneshot $PROP'"
add exec_real_agent_nocheck  "$H $P $SR agent2 $AGENT $PROP"
add resident_abstract        "$H $P $SR abs adb2-acs $PROP out/secret"
add resident_abstract_noauth "$H $P $SR absn adb2-acs-noauth $PROP"
add resident_tcp             "$H $P $SR tcp 47311 $PROP out/secret"
add hostd_unix               "$H - - unix out/hostd.sock $PROP"
MISS="$H $P $SR auto adb2-acs-auto $PROP out/secret $D/agentd"
KILL="$H $P $SR exec \"pkill -f '[a]gentd start abs adb2-acs-auto'; while pgrep -f '[a]gentd start abs adb2-acs-auto' >/dev/null; do sleep 0.01; done; true\""
{ echo "date: $(date -u +%FT%TZ)"; echo "host: $(uname -sm) $(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
  echo "transport: $LABEL"; echo "quiet gate (load1<5, no rustc): $gate (waited ${waited}s)"
  echo "loadavg_start: $(sysctl -n vm.loadavg)"; echo "rustc_running: $(pgrep -x rustc | wc -l | tr -d ' ')"
  # a phone's model/serial/property values must not land in committed files: only emulators are described
  if [ "$LABEL" = emulator ]; then echo "device: $(adb -s $SR shell 'echo $(getprop ro.product.model) sdk=$(getprop ro.build.version.sdk) $(getprop ro.build.type)')"
  else echo "device: $LABEL (details withheld)"; fi
  echo "adb: $(adb version | sed -n 2p)"; echo "rounds=$ROUNDS runs=$RUNS prop=$PROP"; } > "$R/env.txt"
want=$(adb -s "$SR" shell getprop "$PROP")
verify() { local name=$1 got; got=$(eval "$2" 2>"$R/.err") || true
  if [ "$got" != "$want" ]; then echo "VERIFY FAIL $name: $( [ "$LABEL" = emulator ] && echo "[$got]") $(cat "$R/.err")" | tee -a "$R/verify.txt"; exit 1; fi
  echo "verify ok $name" >> "$R/verify.txt"; }
for i in "${!NAMES[@]}"; do verify "${NAMES[$i]}" "${CMDS[$i]}"; done
out/adb2 agent getprop -s $SR $PROP 2>&1 >/dev/null | grep -qx "via: agent" || { echo "VERIFY FAIL adb2_agent_cold_today did not route via agent" | tee -a "$R/verify.txt"; exit 1; }
echo "verify ok adb2_agent_cold_today routed via: agent" >> "$R/verify.txt"
eval "$KILL" >/dev/null; verify miss_then_start "$MISS"
args=(); for i in "${!NAMES[@]}"; do args+=(-n "${NAMES[$i]}" "${CMDS[$i]}"); done
for r in $(seq 1 "$ROUNDS"); do
  echo "round $r loadavg $(sysctl -n vm.loadavg)" >> "$R/env.txt"
  hyperfine -N --style none -w 2 -r "$RUNS" --export-json "$R/round$r.json" "${args[@]}" >/dev/null 2>&1
  hyperfine -N --style none -r "$RUNS" --prepare "$KILL" --export-json "$R/miss$r.json" -n miss_then_start "$MISS" >/dev/null 2>&1
done
rm -f "$R/.err"; echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$R/env.txt"
python3 -I summarize.py "$R" | tee "$R/summary.md"
