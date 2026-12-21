#!/usr/bin/env bash
# 1 s rustc / cargo watcher: prints a line only when one is running
while :; do n=$(pgrep -x rustc | wc -l | tr -d ' '); [ "$n" != 0 ] && echo "$(date +%T) rustc=$n $(pgrep -lx rustc | head -2 | tr '\n' ' ')"; sleep 1; done
