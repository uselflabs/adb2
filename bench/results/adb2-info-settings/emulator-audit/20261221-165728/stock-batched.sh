#!/bin/sh
exec adb -P 5136 -s emulator-5570 shell -n "$(cat /Users/tronglb/Task/adb2-wt/perf-137/bench/results/adb2-info-settings/emulator-audit/20261221-165728/batched-script.txt)" >/dev/null
