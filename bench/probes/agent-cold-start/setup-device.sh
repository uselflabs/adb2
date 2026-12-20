#!/usr/bin/env bash
# Device side for run.sh: push the probes to /data/local/tmp/acs (0700) and a fresh 32-byte secret
# (0600; host copy out/secret), start resident agentd on @adb2-acs, @adb2-acs-noauth (no auth) and
# 127.0.0.1:47311 (TTL 1800 s), deploy the real adb2-agent via one `adb2 agent getprop`, and start
# hostd on out/hostd.sock (PID in out/hostd.pid).   Teardown: ./setup-device.sh down
set -euo pipefail
cd "$(dirname "$0")"
: "${ACS_PORT:?}" "${ACS_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$ACS_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
D=/data/local/tmp/acs; A=(adb -s "$ACS_SERIAL")
[ -f out/hostd.pid ] && kill "$(cat out/hostd.pid)" 2>/dev/null || true
if [ "${1:-}" = down ]; then
  "${A[@]}" shell "pkill -x agentd; rm -rf $D /data/local/tmp/adb2-agent-*" || true; rm -f out/secret out/hostd.*; exit 0
fi
(umask 077; head -c 32 /dev/urandom > out/secret)
"${A[@]}" shell "mkdir -p $D && chmod 700 $D"
"${A[@]}" push -q out/agentd out/oneshot out/secprobe "$D/"
"${A[@]}" push -q out/secret "$D/secret"
"${A[@]}" shell "chmod 600 $D/secret; chmod 755 $D/agentd $D/oneshot $D/secprobe; pkill -x agentd; \
  $D/agentd start abs adb2-acs $D/secret 1800; $D/agentd start absn adb2-acs-noauth $D/secret 1800; \
  $D/agentd start tcp 47311 $D/secret 1800"
out/adb2 agent getprop -s "$ACS_SERIAL" ro.build.id >/dev/null
out/hostd "$ACS_PORT" "$ACS_SERIAL" adb2-acs out/secret out/hostd.sock > out/hostd.log 2>&1 &
echo $! > out/hostd.pid; sleep 0.5; cat out/hostd.log
