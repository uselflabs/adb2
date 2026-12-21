#!/usr/bin/env bash
# hyperfine --prepare for the miss commands: wait for a background start to finish, then kill the
# daemon on the device but keep the host record (what a TTL expiry or a reboot leaves), and clear
# the start lock. Args: adb2 binary, serial, state dir.
A2=$1; S=$2; STATE=$3
for _ in $(seq 1 100); do ls "$STATE"/*.lock >/dev/null 2>&1 || break; sleep 0.05; done
adb -s "$S" shell "for p in \$(pgrep -f '[a]db2-agent.*--listen'); do kill \$p; done; true" >/dev/null 2>&1
for _ in $(seq 1 40); do adb -s "$S" shell "pgrep -f '[a]db2-agent.*--listen'" >/dev/null 2>&1 || break; sleep 0.05; done
rm -f "$STATE"/*.lock
