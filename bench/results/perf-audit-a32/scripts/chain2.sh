#!/usr/bin/env bash
set -u
S=${SCRATCH:?set SCRATCH}; export SCRATCH=$S
cd $S/wt
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
SER=$(cat $S/usb.serial)
export GATE_MAX=${GATE_MAX:-5} GATE_USB=1 ANDROID_ADB_SERVER_PORT=5146 ADB_BENCH_PORT=5146 ADB_BENCH_SERIAL=$SER
export ADB_BENCH_SESSION=audit-a32-$(date +%Y%m%d-%H%M%S)
echo "session $ADB_BENCH_SESSION"
srv() { echo "server5146=$(lsof -nP -iTCP:5146 -sTCP:LISTEN -t | tr '\n' ,) tid=$(adb devices -l | grep -o 'transport_id:[0-9]*') screen=$(adb -s $SER shell 'dumpsys power | grep -m1 mWakefulness=; dumpsys window | grep -m1 -o "isKeyguardShowing=[a-z]*"' 2>/dev/null | tr -d '\r' | tr -s ' \n' ' ')"; }
step() { local n=$1; shift; $S/gate2.sh || exit 1
  echo "STEP $n pre $(srv)"
  local a=$(date +%T); echo "STEP $n start $a"; "$@"; local b=$(date +%T)
  echo "STEP $n end $b load=$(sysctl -n vm.loadavg) inrun-max-load1=$($S/maxload.sh $a $b) rustc-1s-hits=$(awk -v a=$a -v b=$b '$1>=a && $1<=b' $S/rwatch.log | wc -l | tr -d ' ')"
  echo "STEP $n post $(srv)"; }
P=bench/results/perf-audit-a32
floor() { local d=$P/$(date +%Y%m%d-%H%M%S)-usb-a32-floor; mkdir -p $d; python3 -I bench/probes/floor_probe.py $SER 5146 > $d/FLOOR.txt 2>&1; }
step floor floor
[ -n "${SKIP_STALL:-}" ] || step stall env SERIAL=$SER PORT=5146 OUT=$P/$(date +%Y%m%d-%H%M%S)-usb-a32-stall N=60 bench/probes/signoff/stall_repro.sh
step stock3 env LABEL=stock-adb-usb-a32 bench/run.sh
step adb2b  env ADB_BIN=target/release/adb2 LABEL=adb2-usb-a32 bench/run.sh
step stock4 env LABEL=stock-adb-usb-a32 bench/run.sh
step screencap env SERIAL=$SER PORT=5146 OUT=$P/$(date +%Y%m%d-%H%M%S)-usb-a32-screencap ROUNDS=8 RUNS=6 bench/probes/signoff/screencap.sh
echo CHAIN DONE
