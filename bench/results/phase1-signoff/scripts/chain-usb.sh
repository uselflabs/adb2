#!/usr/bin/env bash
set -u
S=${SCRATCH:?set SCRATCH to a private scratch dir}
cd "$(git rev-parse --show-toplevel)"
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
SER=$(cat $S/usb.serial)
export GATE_MAX=${GATE_MAX:-4} GATE_USB=1 ANDROID_ADB_SERVER_PORT=5146 ADB_BENCH_PORT=5146 ADB_BENCH_SERIAL=$SER
export ADB_BENCH_SESSION=signoff-a04-$(date +%Y%m%d-%H%M%S)
echo "session $ADB_BENCH_SESSION"
step() { local n=$1; shift; $S/gate.sh || exit 1
  local a=$(date +%T); echo "STEP $n start $a"; "$@"; local b=$(date +%T); echo "STEP $n end $b load=$(sysctl -n vm.loadavg) inrun-max-load1=$($S/maxload.sh $a $b)"; }
step stock1 env LABEL=stock-adb-usb-a04 bench/run.sh
step adb2   env ADB_BIN=target/release/adb2 LABEL=adb2-usb-a04 bench/run.sh
step stock2 env LABEL=stock-adb-usb-a04 bench/run.sh
step extra  env SERIAL=$SER PORT=5146 OUT=bench/results/phase1-signoff/$(date +%Y%m%d-%H%M%S)-usb-a04-extra ROUNDS=8 RUNS=10 bench/probes/signoff/extra.sh
echo CHAIN DONE
