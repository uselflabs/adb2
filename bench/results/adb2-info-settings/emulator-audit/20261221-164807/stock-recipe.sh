#!/bin/sh
while IFS= read -r c; do adb -s emulator-5570 shell -n "$c" >/dev/null; done < bench/results/adb2-info-settings/emulator-audit/20261221-164807/recipe-commands.txt
