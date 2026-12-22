#!/bin/bash
adb -s emulator-5576 shell uiautomator dump /data/local/tmp/adb2-bench-ui-82187.xml >/dev/null; adb -s emulator-5576 exec-out cat /data/local/tmp/adb2-bench-ui-82187.xml | xmllint --xpath "//node[@text='$FIND_TEXT']/@bounds" - 2>/dev/null
