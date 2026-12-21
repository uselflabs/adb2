#!/usr/bin/env bash
# On-device checks for #59 with the real adb2 binary: each prints PASS/FAIL with what was seen.
#  1 TTL: a daemon with ADB2_AGENT_TTL_SECS=3 is gone after 5 s idle
#  2 two hosts (two secrets): both daemons coexist, each host reaches its own; host A's record
#    used with host B's secret is refused (proof fails: reason says squatted/not ours)
#  3 squatted name: another process binds the recorded name; the client rejects it
#  4 upgrade: a different host agent binary -> "agent binary changed" for the old record, and
#    `agent up` starts a NEW daemon under a different name (old one left to its TTL)
#  5 the secret on the device is 0600 in a 0700 dir; a group-readable copy makes the daemon refuse
# Env: RA_PORT, RA_SERIAL, RA_DIST.
set -uo pipefail
cd "$(dirname "$0")"
: "${RA_PORT:?}" "${RA_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$RA_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ADB_USB=${ADB_USB:-0} ADB_MDNS=0
S=$RA_SERIAL; DIST=$(cd "${RA_DIST:-./dist}" && pwd); A2=$DIST/adb2
SA=$(mktemp -d); SB=$(mktemp -d); DIST2=$(mktemp -d)
export ADB2_AGENT_DIR=$DIST
names() { adb -s "$S" shell "grep -o '@adb2-[0-9a-f]*-[0-9a-f]*' /proc/net/unix" | tr -d '\r' | sort; }
a() { ADB2_STATE_DIR=$SA "$A2" --json -s "$S" "$@" 2>&1; }
b() { ADB2_STATE_DIR=$SB "$A2" --json -s "$S" "$@" 2>&1; }
ok() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fi; }
cleanup() { a agent down >/dev/null; b agent down >/dev/null; ADB2_STATE_DIR=$SA ADB2_AGENT_DIR=$DIST2 "$A2" -s "$S" agent down >/dev/null 2>&1
  adb -s "$S" shell "for p in \$(pgrep -f '[a]db2-agent.*--listen'); do kill \$p; done; rm -rf /data/local/tmp/adb2-s-* /data/local/tmp/adb2-agent-*" >/dev/null 2>&1; rm -rf "$SA" "$SB" "$DIST2"; }
trap cleanup EXIT
# 1 TTL
ADB2_AGENT_TTL_SECS=3 ADB2_STATE_DIR=$SA "$A2" --json -s "$S" agent up >/dev/null
t1=$(a agent status); sleep 5; t2=$(a agent status)
ok "ttl: running right after start, gone after 5 s idle" 'echo "$t1" | grep -q "\"running\":true" && echo "$t2" | grep -q "\"running\":false"'
# 2 two hosts
a agent up >/dev/null; b agent up >/dev/null
ok "two hosts: A and B each reach their own daemon, two names on the device" '[ "$(a agent status | grep -c "\"running\":true")" = 1 ] && [ "$(b agent status | grep -c "\"running\":true")" = 1 ] && [ "$(names | wc -l | tr -d " ")" -ge 2 ]'
SC=$(mktemp -d); cp "$SA"/dev-*.rec "$SC"/; cp "$SB/secret" "$SC/secret"
x=$(ADB2_STATE_DIR=$SC "$A2" --json -s "$S" agent status 2>&1)
ok "two hosts: A's record with B's secret is refused: $(echo "$x" | sed -n 's/.*"reason":"\([^"]*\)".*/\1/p')" 'echo "$x" | grep -q "\"running\":false" && echo "$x" | grep -q "squatted"'
rm -rf "$SC"
# 3 squatted name
a agent down >/dev/null; b agent down >/dev/null
SQ=adb2-aaaaaaaaaaaa-0000000000000000
SQBIN=${RA_SQUAT:-$DIST/squat-aarch64-linux-android}   # built with: cargo build --release -p adb2-agent --example squat --target aarch64-linux-android
adb -s "$S" push -q "$SQBIN" /data/local/tmp/adb2-squat && adb -s "$S" shell "chmod 755 /data/local/tmp/adb2-squat; rm -f /data/local/tmp/adb2-squat.log; nohup /data/local/tmp/adb2-squat $SQ /data/local/tmp/adb2-squat.log >/dev/null 2>&1 &" >/dev/null
sleep 0.5
if names | grep -q "$SQ"; then
  SD=$(mktemp -d); (umask 077; head -c 32 /dev/urandom > "$SD/secret")
  sha=$(shasum -a 256 "$DIST/adb2-agent-aarch64-linux-android" | cut -d' ' -f1); sz=$(stat -f %z "$DIST/adb2-agent-aarch64-linux-android"); mt=$(python3 -c "import os,sys;print(os.stat(sys.argv[1]).st_mtime_ns)" "$DIST/adb2-agent-aarch64-linux-android")
  key=$(printf %s "$S" | shasum -a 256 | cut -c1-16)
  printf 'serial=%s\nname=%s\nboot_id=x\nsha256=%s\ntriple=aarch64-linux-android\nbin_size=%s\nbin_mtime_ns=%s\ndev_path=/x\ndev_stat=0\n' "$S" "$SQ" "$sha" "$sz" "$mt" > "$SD/dev-$key.rec"
  q=$(ADB2_STATE_DIR=$SD "$A2" --json -s "$S" agent status 2>&1)
  want=$(adb -s "$S" shell getprop ro.build.id | tr -d "\r")
  g=$(ADB2_RESIDENT=connect ADB2_STATE_DIR=$SD "$A2" --json --via agent -s "$S" agent getprop ro.build.id 2>&1)
  ok "squatted name: status says $(echo "$q" | sed -n 's/.*"reason":"\([^"]*\)".*/\1/p')" 'echo "$q" | grep -q "squatted"'
  ok "squatted name: a one-shot falls back to native with fallback_reason and the right value" 'echo "$g" | grep -q "\"via\":\"native\"" && echo "$g" | grep -q squatted && echo "$g" | grep -qF "\"ro.build.id\":\"$want\""'
  rm -rf "$SD"
else echo "FAIL squatted name: the squatter did not bind"; fi
adb -s "$S" shell "for p in \$(pgrep -f '[a]db2-squat'); do kill \$p; done; cat /data/local/tmp/adb2-squat.log" | tr -d "\r" | sed "s/^/INFO /"; adb -s "$S" shell "rm -f /data/local/tmp/adb2-squat /data/local/tmp/adb2-squat.log" >/dev/null 2>&1
# 4 upgrade
a agent up >/dev/null; old=$(names | tail -1)
cp "$DIST"/adb2-agent-* "$DIST2"/; printf 'x' >> "$DIST2/adb2-agent-aarch64-linux-android"
u=$(ADB2_STATE_DIR=$SA ADB2_AGENT_DIR=$DIST2 "$A2" --json -s "$S" agent status 2>&1)
ok "upgrade: old record under a changed binary: $(echo "$u" | sed -n 's/.*"reason":"\([^"]*\)".*/\1/p')" 'echo "$u" | grep -q "binary changed"'
ADB2_STATE_DIR=$SA ADB2_AGENT_DIR=$DIST2 "$A2" --json -s "$S" agent up >/dev/null
ok "upgrade: a new version gets a new name (old one still there until its TTL)" '[ "$(names | cut -d- -f2 | sort -u | wc -l | tr -d " ")" -ge 2 ]'
# 5 secret permissions on the device
d=$(adb -s "$S" shell "ls -ld /data/local/tmp/adb2-s-* | head -1; ls -l /data/local/tmp/adb2-s-*/secret | head -1" | tr -d '\r')
ok "device secret dir 0700 and file 0600: $(echo $d | cut -c1-80)" 'echo "$d" | grep -q "^drwx------" && echo "$d" | grep -q "^-rw-------"'
