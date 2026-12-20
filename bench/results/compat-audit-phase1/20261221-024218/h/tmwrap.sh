#!/bin/sh
# adb2 with a timeout that is never reached
exec <worktree>/target/release/adb2 --timeout 600000 "$@"
