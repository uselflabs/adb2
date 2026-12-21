#!/usr/bin/env bash
# Kill test for the resident agent (#59): same session, interleaved rounds, the real adb2 binary.
#   stock_shell_getprop   adb -s S shell getprop P
#   adb2_shell_getprop    adb2 -s S shell getprop P            (the native route: the 1.0x reference)
#   resident_hit          adb2 -s S --via agent agent getprop P   (daemon up: connect + one frame)
# and, per round, the miss call with and without its background start (the difference is what the
# start adds to the call that triggers it; bar: <= 1 ms):
#   miss_trigger          same command, daemon gone, record stale: native route + background start
#   miss_control          same, ADB2_RESIDENT=connect: native route, no start
# Every command's stdout is compared byte for byte (cmp) with `adb shell getprop` first.
#
# Env: RA_PORT (private adb server port 5130-5199), RA_SERIAL, RA_DIST (dir with adb2 and
#      adb2-agent-<triple>; default ./dist), ROUNDS (8), RUNS (15), PROP (ro.build.id),
#      LABEL (emulator | usb-phone), WAIT_MAX (900 s for load1 < 5 and no rustc).
# Result: bench/results/resident-agent/<LABEL>-<ts>/ (hyperfine JSON per round, env.txt, summary.md).
# The host secret lives in a temp state dir that is deleted at the end; nothing secret is saved.
# USB phone run: LABEL=usb-phone RA_SERIAL=<serial> ADB_USB=1 RA_PORT=<port> ./run.sh (an adb server
# that owns the phone; read-mostly: it pushes the agent to /data/local/tmp and removes it again).
set -euo pipefail
cd "$(dirname "$0")"
: "${RA_PORT:?}" "${RA_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$RA_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ADB_USB=${ADB_USB:-0} ADB_MDNS=0
ROUNDS=${ROUNDS:-8}; RUNS=${RUNS:-15}; PROP=${PROP:-ro.build.id}; LABEL=${LABEL:-emulator}; WAIT_MAX=${WAIT_MAX:-900}
S=$RA_SERIAL; DIST=$(cd "${RA_DIST:-./dist}" && pwd); A2=$DIST/adb2
TS=$(date +%Y%m%d-%H%M%S); R=$(pwd)/../../results/resident-agent/$LABEL-$TS; mkdir -p "$R"
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE ADB2_AGENT_DIR=$DIST
cleanup() { "$A2" -s "$S" agent down >/dev/null 2>&1 || true; rm -rf "$STATE"; }
trap cleanup EXIT
load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
waited=0; while { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && [ $waited -lt "$WAIT_MAX" ]; do sleep 15; waited=$((waited+15)); done
gate=met; { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && gate="NOT MET after ${WAIT_MAX}s (absolute ms inflated; use ratios)"
{ echo "date: $(date -u +%FT%TZ)"; echo "host: $(uname -sm) $(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
  echo "transport: $LABEL"; echo "quiet gate (load1<5, no rustc): $gate (waited ${waited}s)"
  echo "loadavg_start: $(sysctl -n vm.loadavg)"
  if [ "$LABEL" = emulator ]; then echo "device: $(adb -s "$S" shell 'echo $(getprop ro.product.model) sdk=$(getprop ro.build.version.sdk)')"; else echo "device: $LABEL (details withheld)"; fi
  echo "adb: $(adb version | sed -n 2p)"; echo "adb2: $("$A2" --version 2>&1 | head -1)"; echo "rounds=$ROUNDS runs=$RUNS prop=$PROP"; } > "$R/env.txt"
# --- daemon up, then byte-compare every route with stock
"$A2" --json -s "$S" agent up > "$R/up.json"; grep -q '"running":true' "$R/up.json" || { echo "agent up failed"; cat "$R/up.json"; exit 1; }
adb -s "$S" shell getprop "$PROP" | tr -d '\r' > "$R/want.txt"
"$A2" -s "$S" shell getprop "$PROP" > "$R/got_native.txt"
"$A2" -s "$S" --via agent agent getprop "$PROP" > "$R/got_hit.txt" 2> "$R/hit.err"
cmp "$R/want.txt" "$R/got_native.txt" && cmp "$R/want.txt" "$R/got_hit.txt" && echo "verify ok: stock == adb2 shell == resident hit (cmp)" > "$R/verify.txt"
grep -qx "via: agent" "$R/hit.err" || { echo "VERIFY FAIL: the hit did not route via agent: $(cat "$R/hit.err")" | tee -a "$R/verify.txt"; exit 1; }
echo "verify ok: hit routed via: agent" >> "$R/verify.txt"
rm -f "$R/got_native.txt" "$R/got_hit.txt" "$R/want.txt"   # property values of a phone stay out of the repo
# --- rounds
PREP="$(pwd)/prep_miss.sh"
MISS="$A2 -s $S --via agent agent getprop $PROP"
for r in $(seq 1 "$ROUNDS"); do
  echo "round $r loadavg $(sysctl -n vm.loadavg)" >> "$R/env.txt"
  "$A2" -s "$S" agent up >/dev/null    # daemon up for the hit commands
  hyperfine -N --style none -w 3 -r "$RUNS" --export-json "$R/round$r.json" \
    -n stock_shell_getprop "adb -s $S shell getprop $PROP" \
    -n adb2_shell_getprop "$A2 -s $S shell getprop $PROP" \
    -n resident_hit "$A2 -s $S --via agent agent getprop $PROP" >/dev/null 2>&1
  # per-run prepare: daemon killed on the device (record left behind), start lock cleared
  hyperfine --shell sh --style none -r "$RUNS" --prepare "$PREP $A2 $S $STATE" --export-json "$R/miss$r.json" \
    -n miss_trigger "$MISS" -n miss_control "ADB2_RESIDENT=connect $MISS" >/dev/null 2>&1
done
echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$R/env.txt"
python3 -I summarize.py "$R" | tee "$R/summary.md"
