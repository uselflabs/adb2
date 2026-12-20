#!/bin/sh
# adb2 with a timeout that is never reached; ADB2BIN = path of the adb2 binary under test
exec "${ADB2BIN:?set ADB2BIN}" --timeout 600000 "$@"
