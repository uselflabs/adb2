#!/usr/bin/env bash
# Two daemon starts at the same moment (what a one-shot's background start and an `agent up` or a
# `serve` inline start can do): N times, daemon down, then two `adb2 agent up` in parallel.
# Counts failed starts and how many daemons of this run's secret are left (more than 1 = an orphan
# the record does not point at, alive until its idle TTL).
# Env: RA_PORT, RA_SERIAL, RA_DIST, N (20), LABEL. Result: results/resident-agent/race-<LABEL>-<ts>/
set -uo pipefail
cd "$(dirname "$0")"
: "${RA_PORT:?}" "${RA_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$RA_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ADB_USB=${ADB_USB:-0} ADB_MDNS=0
N=${N:-20}; LABEL=${LABEL:-emulator}; S=$RA_SERIAL; DIST=$(cd "${RA_DIST:-./dist}" && pwd); A2=$DIST/adb2
R=$(pwd)/../../results/resident-agent/race-$LABEL-$(date +%Y%m%d-%H%M%S); mkdir -p "$R"
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE ADB2_AGENT_DIR=$DIST
"$A2" -s "$S" agent up >/dev/null
SD=$(adb -s "$S" shell "ps -A -o ARGS | grep '[a]db2-agent.*--listen'" | tr -d '\r' | sed -n 's#.*--listen \(/data/local/tmp/adb2-s-[0-9a-f]*\)/.*#\1#p' | head -1)
PAT="[a]db2-agent.*--listen $SD/"
killall_mine() { adb -s "$S" shell "pkill -f '$PAT'; true" >/dev/null 2>&1; }
trap 'killall_mine; rm -rf "$STATE"; LC_ALL=C find "$R" -type f -exec sed -i "" "s/$S/SERIAL/g" {} +' EXIT
fails=0; orphans=0
for i in $(seq 1 "$N"); do
  killall_mine; sleep 0.2
  "$A2" --json -s "$S" agent up > "$R/a$i.json" 2>&1 & pa=$!
  "$A2" --json -s "$S" agent up > "$R/b$i.json" 2>&1 & pb=$!
  wait $pa; ea=$?; wait $pb; eb=$?
  n=$(adb -s "$S" shell "pgrep -f '$PAT' | wc -l" | tr -d '\r ')
  [ $ea = 0 ] || fails=$((fails+1)); [ $eb = 0 ] || fails=$((fails+1)); [ "$n" -gt 1 ] && orphans=$((orphans+1))
  echo "iter $i exit_a=$ea exit_b=$eb daemons=$n" >> "$R/race.txt"
done
echo "N=$N pairs: failed starts=$fails (of $((2*N))), iterations leaving >1 daemon=$orphans" | tee -a "$R/race.txt"
grep -ho '"message":"[^"]*"' "$R"/*.json | sort | uniq -c >> "$R/race.txt"
