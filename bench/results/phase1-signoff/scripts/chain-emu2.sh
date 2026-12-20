#!/usr/bin/env bash
set -u
S=${SCRATCH:?set SCRATCH to a private scratch dir}
cd "$(git rev-parse --show-toplevel)"
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=5157 ADB_BENCH_PORT=5157 ADB_BENCH_SERIAL=emulator-5574 GATE_MAX=${GATE_MAX:-4}
export ADB_BENCH_SESSION=signoff-emu-$(date +%Y%m%d-%H%M%S)
echo "session $ADB_BENCH_SESSION"
step() { local n=$1; shift; $S/gate.sh || exit 1
  local a=$(date +%T); echo "STEP $n start $a"; "$@"; local b=$(date +%T); echo "STEP $n end $b load=$(sysctl -n vm.loadavg) inrun-max-load1=$($S/maxload.sh $a $b)"; }
step stock1 env LABEL=stock-adb bench/run.sh
step adb2   env ADB_BIN=target/release/adb2 LABEL=adb2 bench/run.sh
step stock2 env LABEL=stock-adb bench/run.sh
echo CHAIN DONE
