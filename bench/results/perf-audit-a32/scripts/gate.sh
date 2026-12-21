#!/usr/bin/env bash
# gate: no rustc, no hyperfine (anyone's), load1 < 5, nothing on 5037; for USB (GATE_USB=1) the phone is `device` on 5146.
# polls every 60 s, up to 3 h.
for i in $(seq 180); do
  l=$(sysctl -n vm.loadavg | awk '{print $2}'); r=$(pgrep -x rustc | wc -l | tr -d ' '); h=$(pgrep -x hyperfine | wc -l | tr -d ' ')
  p=$(lsof -nP -iTCP:5037 -sTCP:LISTEN -t 2>/dev/null | wc -l | tr -d ' '); d=ok
  [ -n "${GATE_USB:-}" ] && d=$(ANDROID_ADB_SERVER_PORT=5146 adb -s "$(cat $(dirname $0)/usb.serial)" get-state 2>/dev/null)
  [ -n "${GATE_USB:-}" ] && [ "$d" = device ] && d=ok
  if [ "$r$h$p" = 000 ] && [ "$d" = ok ] && awk -v l="$l" -v m="${GATE_MAX:-5}" 'BEGIN{exit !(l<m)}'; then echo "gate ok $(date +%T) load=$(sysctl -n vm.loadavg)"; exit 0; fi
  echo "gate wait $(date +%T) load1=$l rustc=$r hyperfine=$h 5037=$p dev=$d"; sleep 60
done; echo "gate timeout $(date +%T)"; exit 1
