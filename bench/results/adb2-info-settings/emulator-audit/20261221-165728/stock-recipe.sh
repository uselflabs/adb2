#!/bin/sh
while IFS= read -r c; do adb -s emulator-5570 shell -n "$c" >/dev/null; done < bench/results/adb2-info-settings/emulator-audit/20261221-165728/recipe-commands.txt
