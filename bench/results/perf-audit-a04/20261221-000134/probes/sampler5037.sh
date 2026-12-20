#!/usr/bin/env bash
export ANDROID_ADB_SERVER_PORT=5146
while :; do echo "$(date +%T) 5037=$(lsof -tnP -iTCP:5037 -sTCP:LISTEN 2>/dev/null | tr '\n' ,) phone=$(adb -s usb-a04 get-state 2>&1) tid=$(adb devices -l | grep -o 'transport_id:[0-9]*')" >> "$1"; sleep 5; done
