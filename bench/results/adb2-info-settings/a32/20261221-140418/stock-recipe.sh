#!/bin/sh
while IFS= read -r c; do adb -s RF8R50RWC5H shell -n "$c" >/dev/null; done < bench/results/adb2-info-settings/a32/20261221-140418/recipe-commands.txt
