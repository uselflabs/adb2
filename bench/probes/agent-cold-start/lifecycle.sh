#!/usr/bin/env bash
# Lifecycle checks for a resident agent (agentd probe), each printed PASS/FAIL with what was seen:
#  1 idle TTL: a daemon started with ttl=3 s is gone after 5 s idle
#  2 two hosts: two daemons with different secrets and names coexist; each answers only its own
#    secret (cross-secret hello is refused)
#  3 survives the end of the exec: stream that started it, and `adb kill-server` + restart
#  4 resident memory (RSS) of an idle daemon
# Env: ACS_PORT, ACS_SERIAL. Needs ./setup-device.sh (agentd + secret on the device).
set -uo pipefail
cd "$(dirname "$0")"
: "${ACS_PORT:?}" "${ACS_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$ACS_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
D=/data/local/tmp/acs; H="out/hostcli $ACS_PORT $ACS_SERIAL"; want=$(adb -s "$ACS_SERIAL" shell getprop ro.build.id)
ok() { local m=$1; [ "${LABEL:-emulator}" = emulator ] || m=${m//$want/<value>}  # no phone values in output
  if eval "$2"; then echo "PASS $m"; else echo "FAIL $m"; fi; }
running() { $H exec "pgrep -f '[a]gentd start abs $1' >/dev/null && echo yes || echo no"; }
# 1 TTL
$H exec "$D/agentd start abs acs-ttl $D/secret 3" >/dev/null
a=$(running acs-ttl); sleep 5; b=$(running acs-ttl)
ok "ttl: running right after start=$a, after 5 s idle=$b" '[ "$a" = yes ] && [ "$b" = no ]'
# 2 two hosts
(umask 077; head -c 32 /dev/urandom > out/secret-hostB)
adb -s "$ACS_SERIAL" push -q out/secret-hostB $D/secret-hostB; $H exec "chmod 600 $D/secret-hostB"
$H exec "$D/agentd start abs acs-hostA $D/secret 60; $D/agentd start abs acs-hostB $D/secret-hostB 60" >/dev/null
A=$($H abs acs-hostA ro.build.id out/secret 2>&1); B=$($H abs acs-hostB ro.build.id out/secret-hostB 2>&1)
X=$($H abs acs-hostB ro.build.id out/secret 2>&1)
ok "two hosts: A own=[$A] B own=[$B] A-secret-on-B=[$X]" '[ "$A" = "$want" ] && [ "$B" = "$want" ] && [ "$X" != "$want" ]'
# 3 survival
$H exec "$D/agentd start abs acs-surv $D/secret 120" >/dev/null
adb kill-server; ADB_USB=0 ADB_MDNS=0 adb start-server >/dev/null 2>&1; adb -s "$ACS_SERIAL" wait-for-device
S=$($H abs acs-surv ro.build.id out/secret 2>&1)
ok "survives stream end + kill-server: [$S]" '[ "$S" = "$want" ]'
# 4 RSS
R=$($H exec "for p in \$(pgrep -f '[a]gentd start abs acs-surv'); do grep VmRSS /proc/\$p/status; done")
echo "INFO idle daemon $R"
$H exec "pkill -f '[a]gentd start abs acs-'; rm -f $D/secret-hostB; true" >/dev/null; rm -f out/secret-hostB
