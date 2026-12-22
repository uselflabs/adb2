#!/bin/bash
exec <repo>/target/release/adb2 -s "$SERIAL" ui find --via agent --text "$FIND_TEXT"
