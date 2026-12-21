#!/usr/bin/env bash
# gate2: no rustc, no hyperfine, load1 < GATE_MAX, phone `device` on 5146 with transport_id:3 (i.e. still held by the
# same server session). A 5037 listener (another session's stray server) is recorded, not blocking. Polls every 30 s.
for i in $(seq 360); do
  l=$(sysctl -n vm.loadavg | awk '{print $2}'); r=$(pgrep -x rustc | wc -l | tr -d ' '); h=$(pgrep -x hyperfine | wc -l | tr -d ' ')
  p=$(lsof -nP -iTCP:5037 -sTCP:LISTEN -t 2>/dev/null | wc -l | tr -d ' ')
  t=$(ANDROID_ADB_SERVER_PORT=5146 adb devices -l 2>/dev/null | grep -o 'device usb.*transport_id:3' | wc -l | tr -d ' ')
  if [ "$r$h" = 00 ] && [ "$t" = 1 ] && awk -v l="$l" -v m="${GATE_MAX:-5}" 'BEGIN{exit !(l<m)}'; then echo "gate ok $(date +%T) load=$(sysctl -n vm.loadavg) 5037-listeners=$p"; exit 0; fi
  echo "gate wait $(date +%T) load1=$l rustc=$r hyperfine=$h 5037=$p phone-tid3=$t"; sleep 30
done; echo "gate timeout $(date +%T)"; exit 1
