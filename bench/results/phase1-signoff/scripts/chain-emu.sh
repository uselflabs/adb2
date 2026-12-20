#!/usr/bin/env bash
set -u
S=${SCRATCH:?set SCRATCH to a private scratch dir}
cd "$(git rev-parse --show-toplevel)"
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=5157 ADB_BENCH_PORT=5157 ADB_BENCH_SERIAL=emulator-5574
export ADB_BENCH_SESSION=signoff-emu-$(date +%Y%m%d-%H%M%S)
echo "session $ADB_BENCH_SESSION"
step() { # name, command...
  local n=$1; shift
  $S/gate.sh || exit 1
  echo "STEP $n start $(date +%T)"; "$@"; echo "STEP $n end $(date +%T) load=$(sysctl -n vm.loadavg)"
}
step stock1 env LABEL=stock-adb bench/run.sh
step adb2   env ADB_BIN=target/release/adb2 LABEL=adb2 bench/run.sh
step stock2 env LABEL=stock-adb bench/run.sh
step verify env BENCH_VERIFY_ONLY=1 ADB_BIN=target/release/adb2 LABEL=verify-adb2-signoff bench/run.sh
step extra  env SERIAL=emulator-5574 PORT=5157 OUT=bench/results/phase1-signoff/$(date +%Y%m%d-%H%M%S)-emulator-extra ROUNDS=8 RUNS=15 bench/probes/signoff/extra.sh
floor() { local d=bench/results/phase1-signoff/$(date +%Y%m%d-%H%M%S)-emulator-floor; mkdir -p $d; python3 -I bench/probes/floor_probe.py emulator-5574 5157 > $d/FLOOR.txt 2>&1; }
step floor floor
echo CHAIN DONE
