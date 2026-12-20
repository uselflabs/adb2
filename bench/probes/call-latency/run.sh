#!/usr/bin/env bash
# call-latency probes: one session, stock baseline alongside. For a phone set SERIAL_LABEL=usb-phone
# so env.txt never records its serial (the json/log files hold command lines: do not commit those
# from a phone run without redacting the serial).
#   SERIAL=emulator-5560 PORT=5131 ADB2=<release adb2> OUT=bench/results/call-latency/<ts> \
#     bench/probes/call-latency/run.sh
# Needs: hyperfine, cc, the NDK clang (NDK env var = its bin dir). Pushes /data/local/tmp/cl_agentd
# and starts it; stop it afterwards with `adb shell pkill -x cl_agentd` and remove the file.
set -euo pipefail
: "${SERIAL:?}" "${PORT:?}" "${ADB2:?}" "${OUT:?}"
export ANDROID_ADB_SERVER_PORT=$PORT
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
HERE=$(cd "$(dirname "$0")" && pwd)
STOCK=${STOCK:-$(command -v adb)}
N=${N:-200}
mkdir -p "$OUT"
B=$(mktemp -d)
cc -O2 -o "$B/host_probe" "$HERE/host_probe.c"
cc -O2 -o "$B/nop" "$HERE/nop.c"
"$NDK/aarch64-linux-android30-clang" -O2 -static -o "$B/agentd" "$HERE/agentd.c"

{
  echo "date: $(date -u +%FT%TZ)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"
  echo "transport: ${TRANSPORT:-emulator TCP} (device ${SERIAL_LABEL:-$SERIAL}), private server port $PORT"
  echo "stock: $STOCK $("$STOCK" version | sed -n 2p)"
  echo "stock-sha256: $(shasum -a 256 "$STOCK" | cut -d' ' -f1)"
  echo "adb2: $ADB2"
  echo "adb2-sha256: $(shasum -a 256 "$ADB2" | cut -d' ' -f1)"
  echo "android: $("$STOCK" -s "$SERIAL" shell getprop ro.build.version.release)"
} > "$OUT/env.txt"

"$STOCK" -s "$SERIAL" shell 'pkill -x cl_agentd' || true
"$STOCK" -s "$SERIAL" push "$B/agentd" /data/local/tmp/cl_agentd >/dev/null
"$STOCK" -s "$SERIAL" shell 'setsid /data/local/tmp/cl_agentd serve </dev/null >/dev/null 2>&1 &'
sleep 1
"$STOCK" -s "$SERIAL" shell 'ps -A -o PID,PPID,NAME | grep cl_agentd' > "$OUT/agentd_ps.txt"

# 0. Verify every route against stock before timing: same stdout bytes and exit status.
V='echo out; echo err >&2; exit 7'
{
  echo "stock adb shell: stdout=$("$STOCK" -s "$SERIAL" shell "$V" 2>/dev/null | xxd -p) status=$("$STOCK" -s "$SERIAL" shell "$V" >/dev/null 2>&1; echo $?)"
  echo "stock adb shell (stdout+stderr): $("$STOCK" -s "$SERIAL" shell "$V" 2>&1 | xxd -p)"
  "$B/host_probe" -p "$PORT" -s "$SERIAL" -m s1,x1,v1,ls,lf,lp -c "$V" -v
  echo "pm list packages via shell vs abb_exec (sha256 of bytes):"
  "$STOCK" -s "$SERIAL" shell pm list packages | shasum -a 256
  "$B/host_probe" -p "$PORT" -s "$SERIAL" -m pmsh,abb,abb2 -v | awk -F'out=' '{print $1, $2}' | while read -r m st hex; do
    echo "$m $st $(echo "$hex" | xxd -r -p | shasum -a 256)"; done || true
  echo "abb: exit status vs shell (code, stdout bytes, stderr):"
  python3 -I "$HERE/abb_exit_check.py" "$PORT" "$SERIAL" || true
} > "$OUT/verify.txt"

# 1. Device-internal cost of each process-creation route (no transport).
"$STOCK" -s "$SERIAL" shell /data/local/tmp/cl_agentd bench "$N" > "$OUT/device_spawn.tsv"

# 2. Per-request floor of each route through the adb server, interleaved, raw protocol.
# A failed call is counted in the `fail` column; it does not stop the run.
"$B/host_probe" -p "$PORT" -s "$SERIAL" -m ver,feat,tport,s3,s2,s1,s1e,x1,v1,l0,ls,lf,lp,pmsh,abb,abb2 -n "$N" \
  > "$OUT/routes.tsv" || true
"$B/host_probe" -p "$PORT" -s "$SERIAL" -m pipe -n 3 > "$OUT/pipelined_one_write.tsv" || true

# 3+4. Whole-process timings in R interleaved rounds (each round runs every command 10 times), so
# host-load drift hits all commands alike. summarize.py pools the rounds.
#   CLI: stock vs adb2 vs a minimal C client per route (process spawn included).
#   Passthrough: what adb2 adds before exec'ing stock, isolated by exec'ing a no-op instead.
R=${R:-6}
for r in $(seq 1 "$R"); do
  hyperfine -N -w 2 -r 10 --export-json "$OUT/cli.r$r.json" \
    -n stock_shell_true "$STOCK -s $SERIAL shell true" \
    -n adb2_shell_true "$ADB2 -s $SERIAL shell true" \
    -n c_s3 "$B/host_probe -p $PORT -s $SERIAL -m s3 -n 1" \
    -n c_s1 "$B/host_probe -p $PORT -s $SERIAL -m s1 -n 1" \
    -n c_lp "$B/host_probe -p $PORT -s $SERIAL -m lp -n 1" \
    -n c_l0 "$B/host_probe -p $PORT -s $SERIAL -m l0 -n 1" \
    -n stock_pm_list "$STOCK -s $SERIAL shell pm list packages" \
    -n c_abb "$B/host_probe -p $PORT -s $SERIAL -m abb -n 1" >> "$OUT/cli.log" 2>&1 || true
  hyperfine -N -w 3 -r 10 --export-json "$OUT/passthrough.r$r.json" \
    -n nop "$B/nop version" \
    -n env_nop "env $B/nop version" \
    -n adb2_to_nop "env ADB2_STOCK_ADB=$B/nop $ADB2 version" \
    -n stock_version "$STOCK version" \
    -n adb2_version "$ADB2 version" \
    -n stock_get_state "$STOCK -s $SERIAL get-state" \
    -n adb2_get_state "$ADB2 -s $SERIAL get-state" >> "$OUT/passthrough.log" 2>&1 || true
done
python3 -I "$HERE/summarize.py" "$OUT"/cli.r*.json > "$OUT/cli.tsv"
python3 -I "$HERE/summarize.py" "$OUT"/passthrough.r*.json > "$OUT/passthrough.tsv"
echo "loadavg-end: $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
rm -rf "$B"
