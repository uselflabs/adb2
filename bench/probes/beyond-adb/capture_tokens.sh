#!/usr/bin/env bash
# Capture the stock answers an agent reads for common questions, and their compact adb2-style forms.
# usage: ANDROID_ADB_SERVER_PORT=<port> capture_tokens.sh <serial> <outdir>
set -euo pipefail
S="$1"; O="$2"; ADB="${ADB:-adb}"; H="$(cd "$(dirname "$0")" && pwd)"
a() { "$ADB" -s "$S" "$@"; }
mkdir -p "$O/raw"
a shell am start -W -n com.android.settings/.Settings >/dev/null
sleep 2
a shell uiautomator dump /sdcard/b1.xml >/dev/null; a shell cat /sdcard/b1.xml > "$O/raw/ui_settings.xml"
python3 -I "$H/compact_ui.py" "$O/raw/ui_settings.xml" > "$O/raw/ui_settings.compact"
# Navigate: tap the first row whose label starts with "Network" (what an agent does), then look again.
xy=$(grep -m1 '"Network' "$O/raw/ui_settings.compact" | sed -E 's/.*@([0-9]+),([0-9]+).*/\1 \2/')
a shell input tap $xy; sleep 2
a shell uiautomator dump /sdcard/b2.xml >/dev/null; a shell cat /sdcard/b2.xml > "$O/raw/ui_network.xml"
python3 -I "$H/compact_ui.py" "$O/raw/ui_network.xml" > "$O/raw/ui_network.compact"
python3 -I "$H/compact_ui.py" "$O/raw/ui_network.xml" --diff "$O/raw/ui_settings.xml" > "$O/raw/ui_diff.compact"
a shell rm -f /sdcard/b1.xml /sdcard/b2.xml
a shell dumpsys battery > "$O/raw/dumpsys_battery.txt"
a shell dumpsys thermalservice > "$O/raw/dumpsys_thermal.txt"
a shell cmd battery get temp > "$O/raw/cmd_battery_temp.txt"
a shell dumpsys window > "$O/raw/dumpsys_window.txt"
grep -m1 mCurrentFocus "$O/raw/dumpsys_window.txt" > "$O/raw/focus.txt"
a shell dumpsys activity activities > "$O/raw/dumpsys_activities.txt"
a logcat -d > "$O/raw/logcat_all.txt"
a logcat -d -b crash > "$O/raw/logcat_crash.txt"
a shell dumpsys package com.android.settings > "$O/raw/dumpsys_package.txt"
# token estimate: bytes/4 (rough, labelled [E]-method in the doc; bytes are [M])
for f in "$O"/raw/*; do printf '%s\t%s\t%s\n' "$(basename "$f")" "$(wc -c < "$f" | tr -d ' ')" "$(( ($(wc -c < "$f") + 3) / 4 ))"; done > "$O/tokens.tsv"
cat "$O/tokens.tsv"
