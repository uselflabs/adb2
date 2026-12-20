#!/usr/bin/env bash
S=/private/tmp/claude-501/s/375343187251/scratchpad/a04
OUT=$S/main/bench/results/perf-audit-a04/20261221-000134/probe-coldpush-rerun
mkdir -p $OUT; cp $S/main/bench/results/perf-audit-a04/20261221-000134/probe/names.txt $OUT/
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=5146 ANDROID_SERIAL=usb-a04 ADB2_AGENT_DIR=$S/agentdir VALUES_DIR=$S/vals/probe
P="python3 -I $S/bin/a04.py"; B=$S/spike/target/release/adb2; AG=$S/agentdir/adb2-agent-aarch64-linux-android
for blk in "stock 20 before" "coldpush 20" "stock 20 after"; do
  set -- $blk
  for t in 1 2 3 4 5 6; do
    $S/bin/gate.sh >/dev/null || exit 1
    a=$(date +%s); echo "start $1 $(date +%T) load=$(sysctl -n vm.loadavg)"
    ( while :; do sysctl -n vm.loadavg | awk '{print $2}'; sleep 2; done ) > $OUT/.l & LP=$!
    $P $1 $OUT $B $AG $2 $3 > $OUT/.o
    kill $LP; mx=$(sort -n $OUT/.l | tail -1)
    echo "end $1 $(date +%T) max-load1 $mx"
    if awk "BEGIN{exit !($mx < 6)}"; then cat $OUT/.o; echo "$1 ${3:-} accepted, max load1 $mx" >> $OUT/load.txt; break; fi
    echo "rejected (max load1 $mx), retry"; echo "$1 ${3:-} attempt rejected, max load1 $mx" >> $OUT/load.txt
    sed -i '' "/^$1_/d;/^  $1/d" $OUT/summary.txt 2>/dev/null
  done
done
rm -f $OUT/.l $OUT/.o
