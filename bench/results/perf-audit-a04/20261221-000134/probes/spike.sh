#!/usr/bin/env bash
set -u
S=/private/tmp/claude-501/s/375343187251/scratchpad/a04
OUT=$S/main/bench/results/perf-audit-a04/20261221-000134/probe
mkdir -p $OUT $S/vals/probe
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=5146 ANDROID_SERIAL=usb-a04 ADB2_AGENT_DIR=$S/agentdir VALUES_DIR=$S/vals/probe
$S/bin/sampler.sh $S/logs/spike-load.txt & SP=$!
trap 'kill $SP' EXIT
P="python3 -I $S/bin/a04.py"; B=$S/spike/target/release/adb2; AG=$S/agentdir/adb2-agent-aarch64-linux-android
blk(){ $S/bin/gate.sh || exit 1; echo "start $1 $(date +%T) load=$(sysctl -n vm.loadavg)"; }
fin(){ echo "end $1 $(date +%T) load=$(sysctl -n vm.loadavg)"; }
blk spike_m1m2; (cd $S/spike && PORT=5146 SERIAL=usb-a04 LABEL=usb-a04 TRANSPORT="USB 2" AGENT_DIR=$S/agentdir bench/probes/spike_m1m2.sh); echo "spike rc=$?"; fin spike_m1m2
$P names $OUT $B $AG
blk stock_before; $P stock $OUT $B $AG 20 before; fin stock_before
blk coldpush; $P coldpush $OUT $B $AG 20; fin coldpush
blk cold; $P cold $OUT $B $AG 20; fin cold
blk check; $P check $OUT $B $AG 30; fin check
blk warm; $P warm $OUT $B $AG 100; fin warm
blk stock_after; $P stock $OUT $B $AG 20 after; fin stock_after
echo ALLDONE
