#!/usr/bin/env bash
# Stress probe (not a claim run): does a cold call stay within stock + 200 ms when the agent push
# cannot finish in time? Agent padded with 25,000,000 zero bytes (ELF still runs), so the push over
# USB 2 takes ~1 s. Per round: untimed rm of the padded agent, stock, adb2 cold, stock again; after the
# adb2 call the device is listed for the agent file and .part leftovers. Env: ANDROID_ADB_SERVER_PORT,
# SERIAL, ADB2, BIG (agent dir), STATE, SHOTS, N.
set -uo pipefail
a() { adb -s "$SERIAL" "$@"; }
printf 'round\tname\tms\tload1\tvia\tagent_installed\tjson_duration_ms\tdevice_after\treason\n'
for r in $(seq 0 $((N-1))); do
  while python3 -c 'import os,sys; sys.exit(os.getloadavg()[0] < 8)'; do sleep 5; done
  a shell 'ls /data/local/tmp | grep "\.part" ; rm -f /data/local/tmp/adb2-agent-10c345685320*' | sed "s/^/pre-rm part: /" >&2
  t() { python3 -c 'import time;print(time.perf_counter())'; }
  s0=$(t); a exec-out screencap -p > "$SHOTS/big-$r-stock.png"; s1=$(t)
  j=$(ADB2_AGENT_DIR=$BIG ADB2_STATE_DIR=$STATE "$ADB2" -s "$SERIAL" --json screenshot -o "$SHOTS/big-$r-adb2.png"); s2=$(t)
  dev=$(a shell 'ls -l /data/local/tmp | grep adb2-agent | awk "{print \$5, \$NF}"' | tr '\n' ',')
  s3=$(t); a exec-out screencap -p > "$SHOTS/big-$r-stock_again.png"; s4=$(t)
  L=$(python3 -c 'import os;print("%.2f"%os.getloadavg()[0])')
  python3 - "$r" "$s0" "$s1" "$s2" "$s3" "$s4" "$L" "$j" "$dev" <<'PY'
import json, sys
r, s0, s1, s2, s3, s4, L, j, dev = sys.argv[1], *map(float, sys.argv[2:7]), sys.argv[7], sys.argv[8], sys.argv[9]
js = json.loads(j)
print(f"{r}\tstock\t{(s1-s0)*1e3:.1f}\t{L}")
print(f"{r}\tadb2\t{(s2-s1)*1e3:.1f}\t{L}\t{js.get('via')}\t{js.get('agent_installed')}\t{js.get('duration_ms')}\t{dev}\t{js.get('fallback_reason','')}")
print(f"{r}\tstock_again\t{(s4-s3)*1e3:.1f}\t{L}")
PY
done
