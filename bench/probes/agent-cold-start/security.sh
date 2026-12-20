#!/usr/bin/env bash
# Which agent endpoints can an ordinary app reach? Installs out/secprobe.apk (apk/build-apk.sh),
# then (1) starts its Activity: untrusted_app domain, Java LocalSocket/Socket; (2) runs the native
# secprobe under `run-as` (runas_app domain). Needs ./setup-device.sh (agentd on @adb2-acs and
# 127.0.0.1:47311). Prints the probe's log lines and the AVC denials it caused.
set -uo pipefail
cd "$(dirname "$0")"
: "${ACS_PORT:?}" "${ACS_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$ACS_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
A=(adb -s "$ACS_SERIAL"); PKG=dev.adb2.secprobe
"${A[@]}" install -r -t out/secprobe.apk >/dev/null
"${A[@]}" logcat -c
"${A[@]}" shell am start -W -n $PKG/.Main --es abs adb2-acs --ei tcp 47311 --es squat adb2-acs-squat >/dev/null
sleep 3
echo "== untrusted_app (Activity)"; "${A[@]}" logcat -d -s adb2secprobe:I | grep -v '^-' | LC_ALL=C sed 's/^.*adb2secprobe: //'
echo "== runas_app (run-as + native secprobe)"
"${A[@]}" shell "cat /data/local/tmp/acs/secprobe | run-as $PKG sh -c 'mkdir -p files; cat > files/secprobe; chmod 700 files/secprobe; ./files/secprobe adb2-acs /data/local/tmp/acs.sock 47311 adb2-acs-squat2; rm files/secprobe'"
echo "== AVC denials"; "${A[@]}" logcat -d -b all | grep 'avc:  denied' | grep -E 'secprobe|dev.adb2' | LC_ALL=C sed -E 's/^.*(avc:.*)$/\1/' | sort -u
"${A[@]}" uninstall $PKG >/dev/null
