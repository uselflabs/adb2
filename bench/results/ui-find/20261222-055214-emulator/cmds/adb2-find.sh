#!/bin/bash
exec /Users/tronglb/Task/adb2-wt/ui-find/target/release/adb2 -s emulator-5576 ui find --via agent --text "$FIND_TEXT"
