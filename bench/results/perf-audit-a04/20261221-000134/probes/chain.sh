#!/usr/bin/env bash
set -u
S=/private/tmp/claude-501/s/375343187251/scratchpad/a04
cd $S/main
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=5146 ADB_BENCH_PORT=5146 ADB_BENCH_SERIAL=usb-a04
export ADB_BENCH_SESSION=a04-20261220-231949
echo "session $ADB_BENCH_SESSION"
$S/bin/sampler.sh $S/logs/chain-load.txt & SP=$!
trap 'kill $SP' EXIT
for step in adb2 stock adb2 stock; do
  $S/bin/gate.sh || exit 1
  echo "start $step $(date +%T)"
  if [ $step = stock ]; then LABEL=stock-adb-usb-a04 bench/run.sh
  else ADB_BIN=$S/main/target/release/adb2 LABEL=adb2-usb-a04 bench/run.sh; fi
  echo "end $step $(date +%T) load=$(sysctl -n vm.loadavg)"
done
