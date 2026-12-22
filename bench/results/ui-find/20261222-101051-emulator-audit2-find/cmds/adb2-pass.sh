#!/bin/bash
exec <repo>/target/release/adb2 -s "$SERIAL" exec-out uiautomator dump /dev/tty
