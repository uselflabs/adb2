#!/usr/bin/env bash
# sample host load + rustc count every 5 s into $1 until killed
while :; do echo "$(date +%T) $(sysctl -n vm.loadavg) rustc=$(pgrep -x rustc | wc -l | tr -d ' ')" >> "$1"; sleep 5; done
