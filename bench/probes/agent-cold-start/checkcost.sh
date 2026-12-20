#!/usr/bin/env bash
# What today's cold path spends besides starting the agent: time, from a new host process, the two
# commands adb2-core::agent runs per open (agent_cmd's `id -u` guard around the exec, and the
# parallel `verified()` check stream), each alone, next to stock getprop. Needs the real agent
# deployed (setup-device.sh does it). Env: ACS_PORT, ACS_SERIAL, RUNS (default 30).
set -euo pipefail
cd "$(dirname "$0")"
: "${ACS_PORT:?}" "${ACS_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$ACS_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
P=$ACS_PORT; SR=$ACS_SERIAL; RUNS=${RUNS:-30}; H=out/hostcli
AG=/data/local/tmp/adb2-agent-$(shasum -a 256 out/adb2-agent-aarch64-linux-android | cut -c1-12)
load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
waited=0; while { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; } && [ $waited -lt 900 ]; do sleep 15; waited=$((waited+15)); done
R=../../results/agent-cold-start/checkcost-$(date +%Y%m%d-%H%M%S); mkdir -p "$R"
{ echo "date: $(date -u +%FT%TZ)"; echo "loadavg_start: $(sysctl -n vm.loadavg) (waited ${waited}s)"; echo "rustc_running: $(pgrep -x rustc | wc -l | tr -d ' ')"; } > "$R/env.txt"
CHECK="id -un; id -u; if command -v sha256sum >/dev/null 2>&1 && command -v stat >/dev/null 2>&1; then echo tools; sha256sum $AG 2>/dev/null; stat -c '%a %U' $AG 2>/dev/null; fi"
GUARD="if [ \"\$(id -u 2>/dev/null || echo 0)\" = 0 ]; then echo ROOT; else exec true; fi"
$H $P $SR exec "$CHECK" > "$R/check-output.txt"; grep -q "^tools$" "$R/check-output.txt" && grep -q "^755 " "$R/check-output.txt" || { echo "check stream output unexpected" >&2; exit 1; }
hyperfine -N --style none -w 3 -r "$RUNS" --export-json "$R/hyperfine.json" \
  -n stock_shell_getprop "adb -s $SR shell getprop ro.build.id" \
  -n exec_true "$H $P $SR exec true" \
  -n exec_idu_guard "$H $P $SR exec '$GUARD'" \
  -n exec_check_stream "$H $P $SR exec \"$CHECK\"" >/dev/null
sed -i '' 's/^[0-9a-f]\{64\}/<sha256>/' "$R/check-output.txt"; sed -i '' '1s/.*/<user>/' "$R/check-output.txt"
echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$R/env.txt"
python3 -I - "$R/hyperfine.json" <<'PY' | tee "$R/summary.md"
import json,statistics,sys
rs=json.load(open(sys.argv[1]))["results"]; med={r["name"]:statistics.median(m["time_wall_clock"]["value"] for m in r["measurements"]) for r in rs}
print("| command (new host process) | median (ms) |\n|---|---:|")
for k,v in med.items(): print(f"| {k} | {v*1000:.2f} |")
PY
