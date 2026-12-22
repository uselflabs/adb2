#!/bin/bash
exec ~/Library/Android/sdk/platform-tools/adb -s "$SERIAL" exec-out uiautomator dump /dev/tty
