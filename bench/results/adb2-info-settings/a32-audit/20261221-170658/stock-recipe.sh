#!/bin/sh
cd "$(dirname "$0")" || exit 1
while IFS= read -r c; do adb -P 5146 -s RF8R50RWC5H shell -n "$c" >/dev/null; done < recipe-commands.txt
