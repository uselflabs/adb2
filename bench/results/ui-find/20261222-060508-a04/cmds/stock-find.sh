#!/bin/bash
adb -s <A04> shell uiautomator dump /data/local/tmp/adb2-bench-ui-97202.xml >/dev/null; adb -s <A04> exec-out cat /data/local/tmp/adb2-bench-ui-97202.xml | xmllint --xpath "//node[@text='$FIND_TEXT']/@bounds" - 2>/dev/null
