#!/usr/bin/env bash
# usage: runall.sh <label> <adb2-binary-or-adb>   (ports: main 5153, empty 5155, single 5188, fake 5158; device emulator-5572)
R=$(cd "$(dirname "$0")/.." && pwd); H=$R/h; L=$1; export ADB2=$2
export FAKEPY=$(cd "$H/../../../../.." && pwd)/bench/probes/fake_adb_server.py EMPTY=5155
export ADB_USB=0 ADB_MDNS=0
mkdir -p $R/$L
snap() { { echo "== $1 $(date +%T)"; ANDROID_ADB_SERVER_PORT=5153 adb devices -l | awk '{print $1,$2}'; ANDROID_ADB_SERVER_PORT=5188 adb devices | awk '{print $1,$2}'; } >> $R/$L/devices-snapshots.txt; }
for set in common t8; do snap "before $set"; CASES=$H/cases.$set $H/cases.sh $L-$set 5153 emulator-5572 emu $R/$L/$set; snap "after $set"; done
snap "before multi"; CASES=$H/cases.multi $H/cases.sh $L-multi 5153 emulator-5572 emu $R/$L/multi; snap "after multi"
CASES=$H/cases.single $H/cases.sh $L-single 5188 127.0.0.1:5573 emu $R/$L/single; snap "after single"
