#!/usr/bin/env bash
# maxload.sh HH:MM:SS HH:MM:SS -> max load1 in load.log between the two times (same day)
awk -v a="$1" -v b="$2" '$1>=a && $1<=b {gsub(/[{}]/,""); if ($2>m) m=$2} END{print m}' ${SCRATCH:?set SCRATCH to a private scratch dir}/load.log
