#!/usr/bin/env bash
# sample load, rustc, 5037 listener every 5 s
while :; do echo "$(date +%T) $(sysctl -n vm.loadavg) rustc=$(pgrep -x rustc | wc -l | tr -d ' ') l5037=$(lsof -nP -iTCP:5037 -sTCP:LISTEN -t 2>/dev/null | tr '\n' ,)"; sleep 5; done
