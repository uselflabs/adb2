#!/usr/bin/env bash
# Issue #74: what does starting a process cost on the device, next to raw `screencap`?
# Each command runs N times under `toybox time -p` (real/user/sys per run); medians are taken on the host.
# Env (required): ANDROID_ADB_SERVER_PORT, SERIAL, OUT (file). Optional: ADB, N (10).
set -euo pipefail
: "${ANDROID_ADB_SERVER_PORT:?}"; : "${SERIAL:?}"; : "${OUT:?}"
[ "$ANDROID_ADB_SERVER_PORT" != 5037 ] || { echo "refusing port 5037" >&2; exit 2; }
ADB=${ADB:-$HOME/Library/Android/sdk/platform-tools/adb}
N=${N:-10}
{
  echo "spawn cost, n=$N each, toybox time -p, $(date -u +%FT%TZ), load1 $(sysctl -n vm.loadavg | awk '{print $2}')"
  for c in "toybox true" "sh -c :" "screencap -h" "wm size" "screencap"; do
    "$ADB" -s "$SERIAL" shell "for i in \$(seq 1 $N); do toybox time -p $c 2>&1 >/dev/null | grep -E '^(real|user|sys) '; done" \
      | tr -d '\r' | python3 -I -c 'import sys,statistics as st
d={"real":[],"user":[],"sys":[]}
for l in sys.stdin:
    k,v=l.split(); d[k].append(float(v)*1e3)
print(sys.argv[1]+"\t"+"\t".join(f"{k}_median_ms={st.median(v):.1f} (min {min(v):.1f}, max {max(v):.1f}, n={len(v)})" for k,v in d.items()))' "$c"
  done
  echo "load1_end $(sysctl -n vm.loadavg | awk '{print $2}')"
} | tee "$OUT"
