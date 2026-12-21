#!/bin/bash
# Read-only probe of the facts `adb2 wait boot|log` relies on (#35 step 0). Changes nothing on the
# device except two `log -t` lines. Usage: ANDROID_ADB_SERVER_PORT=<private port> SERIAL=<serial> probe.sh
set -u
: "${ANDROID_ADB_SERVER_PORT:?set a private server port (5130-5199), never 5037}"
: "${SERIAL:?set SERIAL}"
export ADB_USB=0
S() { adb -s "$SERIAL" "$@"; }
echo "## getprop"; S shell getprop sys.boot_completed | od -c | head -2
echo "## logcat --help"; S shell logcat --help 2>&1 | grep -E -- "-e |-m |-T |regex|max-count"
echo "## date"; S shell 'date +%s.%N'
echo "## sleep .25"; S shell 'sleep 0.25; echo rc=$?'
echo "## timeout"; S shell 'which timeout; timeout 1 sleep 5; echo rc=$?'
echo "## printf hex"; S shell 'R=$(printf "\x61\x25\x62"); echo "[$R]"'
echo "## logcat -d -T epoch -m 1"; T=$(S shell 'date +%s.%N'); S shell "log -t adb2probe hello-1"; S shell "logcat -d -T '$T' -s adb2probe -m 1" | od -c | head -5
echo "## self-match: RE text in the service string (adbd logs it)"; S shell "logcat -d -T 1 -e 'zzself-adb2-mark' -m 1"
echo "## self-match hex-encoded RE"; S shell 'R=$(printf "\x7a\x7a\x73\x65\x6c\x66\x2d\x61\x64\x62\x32\x2d\x6d\x61\x72\x6b"); logcat -d -T 1 -e "$R" -m 1'
