#!/bin/bash
~/Library/Android/sdk/platform-tools/adb -s "$SERIAL" shell uiautomator dump /data/local/tmp/adb2-audit181-23037.xml >/dev/null; ~/Library/Android/sdk/platform-tools/adb -s "$SERIAL" exec-out cat /data/local/tmp/adb2-audit181-23037.xml
