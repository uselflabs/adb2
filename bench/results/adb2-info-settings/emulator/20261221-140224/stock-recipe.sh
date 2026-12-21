#!/bin/sh
while IFS= read -r c; do adb -s emulator-5574 shell -n "$c" >/dev/null; done < bench/results/adb2-info-settings/emulator/20261221-140224/recipe-commands.txt
