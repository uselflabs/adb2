#!/bin/bash
# usage: loop.sh <label> <binary> <iterations> <outdir>
# Runs `exec-out 'head -c 16777216 /dev/zero'` N times, each under a 60 s watchdog.
# On a hang: host `sample`, device ps/wchan/fds, netstat; then kills only the child it started.
label=$1; bin=$2; n=$3; out=$4; mkdir -p "$out"
export ANDROID_ADB_SERVER_PORT=${ANDROID_ADB_SERVER_PORT:-5130} ADB_USB=0 ADB_MDNS=0
S=${SERIAL:-emulator-5560}; hangs=0; bad=0
for i in $(seq $n); do
  if [ -n "$SLOW" ]; then
    # slow consumer: reads 64 KiB then sleeps 20 ms (backpressure on the client socket)
    rm -f "$out/fifo.$label"; mkfifo "$out/fifo.$label"
    perl -e 'open(F,"<",$ARGV[0]);open(O,">",$ARGV[1]);binmode F;binmode O;while(read(F,$b,65536)){print O $b;select(undef,undef,undef,0.02)}' "$out/fifo.$label" "$out/o.$label" &
    cons=$!
    "$bin" -s $S exec-out 'head -c 16777216 /dev/zero' > "$out/fifo.$label" 2>/dev/null &
  else
    "$bin" -s $S exec-out 'head -c 16777216 /dev/zero' > "$out/o.$label" 2>/dev/null &
  fi
  pid=$!; t=0
  while kill -0 $pid 2>/dev/null && [ $t -lt 600 ]; do sleep 0.1; t=$((t+1)); done
  if kill -0 $pid 2>/dev/null; then
    hangs=$((hangs+1)); sz=$(stat -f%z "$out/o.$label")
    echo "HANG $label iter=$i bytes=$sz" | tee -a "$out/hangs.txt"
    sample $pid 3 -file "$out/hang-$label-$i.sample.txt" >/dev/null 2>&1
    { date; netstat -an | grep "\.$ANDROID_ADB_SERVER_PORT "; lsof -p $pid -a -i 2>/dev/null
      adb -s $S shell 'ps -A -o PID,PPID,STAT,WCHAN,NAME | grep -w head; for p in $(pidof head); do cat /proc/$p/wchan; echo; ls -l /proc/$p/fd; done' ; } > "$out/hang-$label-$i.state.txt" 2>&1
    kill $pid; wait $pid 2>/dev/null; [ -n "$cons" ] && kill $cons 2>/dev/null
  else
    wait $pid; rc=$?; [ -n "$cons" ] && wait $cons; sz=$(stat -f%z "$out/o.$label")
    if [ $sz -ne 16777216 ] || [ $rc -ne 0 ]; then bad=$((bad+1)); echo "BAD $label iter=$i rc=$rc bytes=$sz" | tee -a "$out/hangs.txt"; fi
  fi
done
echo "DONE $label n=$n hangs=$hangs bad=$bad load=$(sysctl -n vm.loadavg)" | tee -a "$out/summary.txt"
