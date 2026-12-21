#!/bin/bash
# Read-only probe of the facts `adb2 wait boot|log` relies on (#35 step 0). Changes nothing on the
# device except two `log -t` lines (PR 2 adds read-only probes at the end). Usage: ANDROID_ADB_SERVER_PORT=<private port> SERIAL=<serial> probe.sh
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

echo "## blocking logcat -T <time>: how many of 6 new lines does it see? (emulator [M]: 20/56 seen in one session, 22/24 and 12/12 in two others)"
ok=0; for i in 1 2 3 4 5 6; do M=trial$RANDOM
  ( S shell "t=\$(date +%s.%N); exec timeout 6 logcat -T \"\$t\" -e $M -m 1" > /tmp/adb2-probe-t.txt 2>&1 ) &
  sleep 1.5; S shell "log -t adb2wait $M"; wait; grep -q "$M" /tmp/adb2-probe-t.txt && ok=$((ok+1)); done
echo "blocking logcat saw $ok/6"; rm -f /tmp/adb2-probe-t.txt
echo "## a poll sees its own service request in the log (the reason untagged waits pass adbd:S)"
T=$(S shell 'date +%s.%N'); S shell "logcat -d -T '$T' -e printf -m 1"

# ---- PR 2: ready, wait gone, wait activity, wait cool (read-only) ----
echo "## ready: df -k /data (column 4 is Available)"; S shell 'df -k /data'
echo "## ready: keyguard line"; S shell 'dumpsys window | grep isKeyguardShowing | head -1' | od -c | head -3
echo "## gone: pidof of a running and of a missing name (exit 0 + pids / exit 1 + nothing)"
S shell 'pidof system_server; echo rc=$?; pidof no.such.pkg.adb2; echo rc=$?'
echo "## activity: first ResumedActivity lines"; S shell 'dumpsys activity activities | grep ResumedActivity | head -2'
echo "## cool: cmd battery get temp (tenths of a degree C), then the dumpsys fallback line"
S shell 'cmd battery get temp; echo rc=$?; dumpsys battery | grep temperature'
echo "## cool: thermalservice status and the mType=3 lines"; S shell 'dumpsys thermalservice' | grep -E "Thermal Status|Current temperatures from HAL|mType=3"
echo "## ready: package manager answers (exit 0, prints package:)"; S shell 'pm path android; echo rc=$?'
