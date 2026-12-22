#!/bin/bash
<repo>/target/release/adb2 -s emulator-5576 ui release >/dev/null 2>&1
if [ -s <tmp>/secret ]; then d=$(shasum -a 256 <tmp>/secret | cut -c1-8); ~/Library/Android/sdk/platform-tools/adb -s emulator-5576 shell rm -rf /data/local/tmp/adb2-ui-$d; fi
rm -rf <tmp>; mkdir -p <tmp>
