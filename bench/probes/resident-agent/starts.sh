#!/usr/bin/env bash
# N daemon starts through `exec:` (what `adb2 agent up` does), none may vanish (#59 acceptance).
# Each start is proved alive by an AUTHENTICATED connect (`agent status` runs the handshake with
# the host secret), not by `ps`; then the daemon is stopped with the authenticated SHUTDOWN, so
# every iteration is a cold start. A second status 1 s after the start catches a daemon that dies
# late (the SIGHUP-on-PTY-hangup race of docs/research/agent-cold-start.md).
# Env: RA_PORT, RA_SERIAL, RA_DIST (dir with adb2 + agents), N (default 100), LABEL.
# Result: bench/results/resident-agent/starts-<LABEL>-<ts>/starts.txt
set -uo pipefail
cd "$(dirname "$0")"
: "${RA_PORT:?}" "${RA_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$RA_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ADB_USB=${ADB_USB:-0} ADB_MDNS=0
N=${N:-100}; LABEL=${LABEL:-emulator}; S=$RA_SERIAL; DIST=$(cd "${RA_DIST:-./dist}" && pwd); A2=$DIST/adb2
R=$(pwd)/../../results/resident-agent/starts-$LABEL-$(date +%Y%m%d-%H%M%S); mkdir -p "$R"
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE ADB2_AGENT_DIR=$DIST
trap '"$A2" -s "$S" agent down >/dev/null 2>&1; rm -rf "$STATE"' EXIT
alive=0; vanished=0; late=0; failed=0; ms_sum=0
for i in $(seq 1 "$N"); do
  out=$("$A2" --json -s "$S" agent up 2>&1) || { failed=$((failed+1)); echo "start $i FAILED: $out" >> "$R/starts.txt"; continue; }
  ms=$(echo "$out" | sed -n 's/.*"duration_ms":\([0-9]*\).*/\1/p'); ms_sum=$((ms_sum+${ms:-0}))
  if "$A2" --json -s "$S" agent status | grep -q '"running":true'; then alive=$((alive+1)); else vanished=$((vanished+1)); echo "start $i VANISHED right after the start" >> "$R/starts.txt"; fi
  sleep 1
  if ! "$A2" --json -s "$S" agent status | grep -q '"running":true'; then late=$((late+1)); echo "start $i VANISHED within 1 s" >> "$R/starts.txt"; fi
  "$A2" -s "$S" agent down >/dev/null 2>&1
done
echo "N=$N started_and_authenticated=$alive vanished_immediately=$vanished vanished_within_1s=$late start_failed=$failed mean_up_ms=$((ms_sum/N))" | tee -a "$R/starts.txt"
sleep 1  # SHUTDOWN is acknowledged before the process exits
leftover=$(adb -s "$S" shell "pgrep -f '[a]db2-agent.*--listen' | wc -l" | tr -d '\r')
echo "daemons left on the device after the loop: $leftover" | tee -a "$R/starts.txt"
[ "$vanished" = 0 ] && [ "$late" = 0 ] && [ "$failed" = 0 ]
