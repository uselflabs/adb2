#!/usr/bin/env bash
# usage: runall.sh <label> <adb2-binary-or-adb>
R=$(cd "$(dirname "$0")/.." && pwd); H=$R/h; L=$1; export ADB2=$2
export FAKEPY=/Users/tronglb/Task/adb2/bench/probes/fake_adb_server.py EMPTY=5167
for set in common t8; do CASES=$H/cases.$set $H/cases.sh $L-$set 5165 emulator-5580 emu $R/$L/$set; done
CASES=$H/cases.multi $H/cases.sh $L-multi 5165 emulator-5580 emu $R/$L/multi
CASES=$H/cases.single $H/cases.sh $L-single 5169 127.0.0.1:5581 emu $R/$L/single
