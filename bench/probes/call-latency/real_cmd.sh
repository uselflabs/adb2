#!/usr/bin/env bash
# Same routes as run.sh, but with a real (non-builtin) command, so the pooled shell must still
# fork+exec the binary. `true` is an mksh builtin; this run checks what is left for real commands.
#   SERIAL=emulator-5560 PORT=5131 ADB2=<release adb2> OUT=<dir> [CMD='getprop ro.product.model'] real_cmd.sh
# Needs cl_agentd already running on the device (run.sh starts it).
set -euo pipefail
: "${SERIAL:?}" "${PORT:?}" "${ADB2:?}" "${OUT:?}"
export ANDROID_ADB_SERVER_PORT=$PORT
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
HERE=$(cd "$(dirname "$0")" && pwd)
STOCK=${STOCK:-$(command -v adb)}
CMD=${CMD:-getprop ro.product.model}
N=${N:-100}
R=${R:-6}
mkdir -p "$OUT"
B=$(mktemp -d)
cc -O2 -o "$B/host_probe" "$HERE/host_probe.c"
{
  echo "date: $(date -u +%FT%TZ)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"
  echo "transport: ${TRANSPORT:-emulator TCP} (device ${SERIAL_LABEL:-$SERIAL}), private server port $PORT"
  echo "command: $CMD"
  echo "stock-sha256: $(shasum -a 256 "$STOCK" | cut -d' ' -f1)"
  echo "adb2-sha256: $(shasum -a 256 "$ADB2" | cut -d' ' -f1)"
} > "$OUT/env.txt"
{
  echo "stock: $("$STOCK" -s "$SERIAL" shell "$CMD" | xxd -p | tr -d '\n') status=$("$STOCK" -s "$SERIAL" shell "$CMD" >/dev/null 2>&1; echo $?)"
  "$B/host_probe" -p "$PORT" -s "$SERIAL" -m s1,ls,lp -c "$CMD" -v
} > "$OUT/verify.txt"
"$B/host_probe" -p "$PORT" -s "$SERIAL" -m s1,ls,lf,lp,l0 -c "$CMD" -n "$N" > "$OUT/routes.tsv" || true
# Two stock entries per round (stock_a, stock_b) give the same-session drift check.
for r in $(seq 1 "$R"); do
  hyperfine -N -w 2 -r 10 --export-json "$OUT/cli.r$r.json" \
    -n stock_a "$STOCK -s $SERIAL shell $CMD" \
    -n adb2 "$ADB2 -s $SERIAL shell $CMD" \
    -n c_s1 "$B/host_probe -p $PORT -s $SERIAL -m s1 -n 1 -c '$CMD'" \
    -n c_lp "$B/host_probe -p $PORT -s $SERIAL -m lp -n 1 -c '$CMD'" \
    -n stock_b "$STOCK -s $SERIAL shell $CMD" >> "$OUT/cli.log" 2>&1 || true
done
python3 -I "$HERE/summarize.py" "$OUT"/cli.r*.json > "$OUT/cli.tsv"
echo "loadavg-end: $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
rm -rf "$B"
