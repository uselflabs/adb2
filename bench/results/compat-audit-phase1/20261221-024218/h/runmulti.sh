#!/usr/bin/env bash
# multi-device set again, with a deterministic second transport (adb connect 127.0.0.1:5573 on 5153) instead of another agent's emulator
R=$(cd "$(dirname "$0")/.." && pwd); H=$R/h; export ADB_USB=0 ADB_MDNS=0 FAKEPY=$(cd "$H/../../../../.." && pwd)/bench/probes/fake_adb_server.py EMPTY=5155
for pair in "adb2:$2" "control:adb" "tm60:$H/tmwrap.sh"; do L=${pair%%:*}; B=${pair#*:}; [ $L = adb2 ] && B=$1
  rm -rf $R/$L/multi; { echo "== multi2 $L $(date +%T)"; ANDROID_ADB_SERVER_PORT=5153 adb devices | awk '{print $1,$2}'; } >> $R/$L/devices-snapshots.txt
  ADB2BIN=$1 ADB2=$B CASES=$H/cases.multi $H/cases.sh $L-multi 5153 emulator-5572 emu $R/$L/multi > $R/run-$L-multi.log 2>&1
  { echo "== after multi2 $L"; ANDROID_ADB_SERVER_PORT=5153 adb devices | awk '{print $1,$2}'; } >> $R/$L/devices-snapshots.txt
done
