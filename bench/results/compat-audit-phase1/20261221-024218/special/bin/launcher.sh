#!/bin/sh
# prints the launcher pid, then exec's adb2 with the given args (so adb2 keeps that pid)
echo "launcher=$$"
exec "$A2" "$@"
