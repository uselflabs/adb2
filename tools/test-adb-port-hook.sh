#!/bin/bash
# Tests for the adb server-port guard (#147): the hook backstop, and the settings.json env default.
# Run: tools/test-adb-port-hook.sh. Never reaches port 5037.
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
HOOK="$ROOT/.claude/hooks/guard-adb-port.sh"
fail=0
check() { # check <want-exit> <command>  (2 = blocked, 0 = allowed)
  local want=$1 cmd=$2 got
  jq -n --arg c "$cmd" '{tool_input:{command:$c}}' | "$HOOK" >/dev/null 2>&1
  got=$?
  if [ "$got" != "$want" ]; then echo "FAIL want=$want got=$got: $cmd"; fail=1; else echo "ok   $want: $cmd"; fi
}
# blocked: adb/adb2 plus an explicit route to 5037
check 2 'ANDROID_ADB_SERVER_PORT=5037 adb devices'
check 2 'export ANDROID_ADB_SERVER_PORT=5037; ./target/debug/adb2 devices'
check 2 'adb -P 5037 devices'
check 2 'adb -P5037 kill-server'
check 2 'adb -L tcp:localhost:5037 devices'
check 2 'ADB_SERVER_SOCKET=tcp:127.0.0.1:5037 adb devices'
check 2 'ANDROID_ADB_SERVER_PORT= adb devices'
check 2 'ANDROID_ADB_SERVER_PORT="" adb devices'
check 2 'unset ANDROID_ADB_SERVER_PORT; adb devices'
check 2 'env -u ANDROID_ADB_SERVER_PORT adb devices'
check 2 'env -i adb devices'
check 2 'cd /tmp && /opt/platform-tools/adb -P 5037 start-server'
# allowed: a private port, or no explicit route (the env default makes a bare call fail by design)
check 0 'ANDROID_ADB_SERVER_PORT=5145 adb devices'
check 0 'adb -P 5145 devices'
check 0 'adb -L tcp:localhost:5145 devices'
check 0 'adb devices'
check 0 'adb2 --json version'
# allowed: device-lab step 1 (unset other variables) before a private-port call, and a hermetic private call
check 0 'unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL; ANDROID_ADB_SERVER_PORT=5145 adb devices'
check 0 'unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL && ANDROID_ADB_SERVER_PORT=5145 adb devices'
check 0 'unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=5145
adb devices'
check 0 'unset ANDROID_SERIAL; export ANDROID_ADB_SERVER_PORT=5145; adb2 --json devices'
check 0 'env -u ANDROID_SERIAL ANDROID_ADB_SERVER_PORT=5145 adb devices'
check 0 'env -i ANDROID_ADB_SERVER_PORT=5145 PATH=$PATH adb devices'
check 2 'unset ANDROID_SERIAL ANDROID_ADB_SERVER_PORT; adb devices'
check 2 'unset ANDROID_SERIAL
unset ANDROID_ADB_SERVER_PORT
adb devices'
check 2 'unset -v ANDROID_ADB_SERVER_PORT; adb devices'
check 2 'env -i adb devices; ANDROID_ADB_SERVER_PORT=5145 adb devices'
check 2 'env -i adb devices && echo ANDROID_ADB_SERVER_PORT=5145'
# allowed: 5037 or the variable without adb in command position
check 0 'lsof -nP -iTCP:5037 -sTCP:LISTEN'
check 0 'unset ANDROID_ADB_SERVER_PORT'
check 0 'env -i FOO=1 make'
check 0 'grep -rn "5037" docs'
check 0 'cargo nextest run --workspace'
# fails open on malformed input
echo 'not json' | "$HOOK" >/dev/null 2>&1; [ $? = 0 ] && echo "ok   0: malformed input" || { echo "FAIL malformed input"; fail=1; }

# settings.json env default: a bare stock adb must refuse, not autostart a server on 5037
val=$(jq -r '.env.ANDROID_ADB_SERVER_PORT // empty' "$ROOT/.claude/settings.json")
listeners() { lsof -nP -iTCP:5037 -sTCP:LISTEN 2>/dev/null | sort; }
if [ -z "$val" ]; then echo "FAIL settings.json has no env.ANDROID_ADB_SERVER_PORT"; fail=1
elif [[ $val =~ ^[[:space:]]*[0-9]+[[:space:]]*$ ]]; then echo "FAIL settings.json env value $val is numeric: stock adb would start a server"; fail=1
elif ! command -v adb >/dev/null; then echo "skip env-default check: stock adb not installed"
else
  before=$(listeners)
  out=$(ANDROID_ADB_SERVER_PORT=$val adb devices 2>&1); rc=$?
  after=$(listeners)
  if [ $rc != 0 ] && echo "$out" | grep -q 'must be a positive number' && [ "$before" = "$after" ]; then
    echo "ok   env default: stock adb refuses, rc=$rc, no new 5037 listener ($out)"
  else echo "FAIL env default: rc=$rc out=$out"; fail=1; fi
fi
exit $fail
