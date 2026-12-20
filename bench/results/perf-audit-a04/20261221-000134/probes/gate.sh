#!/usr/bin/env bash
# wait until load1<4, no rustc, nothing listening on 5037, phone is `device` on 5146 (max ~30 min)
export ANDROID_ADB_SERVER_PORT=5146
for i in $(seq 1 360); do
  l=$(sysctl -n vm.loadavg | awk '{print $2}')
  r=$(pgrep -x rustc | wc -l | tr -d ' ')
  h=$(pgrep -f 'hyperfin[e]' | wc -l | tr -d ' ')
  p=$(lsof -nP -iTCP:5037 -sTCP:LISTEN 2>/dev/null | wc -l | tr -d ' ')
  d=$(adb -s usb-a04 get-state 2>/dev/null)
  if awk "BEGIN{exit !($l < 4)}" && [ "$r" = 0 ] && [ "$h" = 0 ] && [ "$p" = 0 ] && [ "$d" = device ]; then
    echo "gate ok $(date +%T) load=$(sysctl -n vm.loadavg)"; exit 0; fi
  [ $((i % 12)) = 1 ] && echo "waiting $(date +%T) load1=$l rustc=$r hyperfine=$h 5037=$p state=$d" >&2
  sleep 5
done
echo "gate timeout" >&2; exit 1
