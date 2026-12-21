#!/bin/bash
# Regression test for .claude/hooks/guard-adb-port.sh: feeds PreToolUse JSON and checks the exit code
# (2 = blocked, 0 = allowed). Run: tools/test-adb-port-hook.sh
HOOK="$(cd "$(dirname "$0")/.." && pwd)/.claude/hooks/guard-adb-port.sh"
fail=0
check() { # check <want-exit> <command>
  local want=$1 cmd=$2 got
  jq -n --arg c "$cmd" '{tool_input:{command:$c}}' | env -u ANDROID_ADB_SERVER_PORT "$HOOK" >/dev/null 2>&1
  got=$?
  if [ "$got" != "$want" ]; then echo "FAIL want=$want got=$got: $cmd"; fail=1; else echo "ok   $want: $cmd"; fi
}
# blocked: a server command with no private port, or the shared port 5037
check 2 'adb devices'
check 2 'adb -s emulator-5554 shell getprop'
check 2 'cd /tmp && adb shell ls'
check 2 'timeout 5 adb wait-for-device'
check 2 'echo hi; ./target/release/adb2 devices'
check 2 '/Users/x/Library/Android/sdk/platform-tools/adb start-server'
check 2 'ANDROID_ADB_SERVER_PORT=5037 adb devices'
check 2 'adb -P 5037 devices'
check 2 'ANDROID_ADB_SERVER_PORT=5131 adb devices; adb -P 5037 kill-server'
check 2 'ANDROID_ADB_SERVER_PORT=6000 adb devices'
check 2 'x=$(adb devices)'
# allowed: a private port 5130-5199, set inline, exported, or with -P
check 0 'ANDROID_ADB_SERVER_PORT=5131 adb devices'
check 0 'export ANDROID_ADB_SERVER_PORT=5146; adb -s R58 shell ls'
check 0 'adb -P 5140 devices'
check 0 'ANDROID_ADB_SERVER_PORT=5199 ./target/debug/adb2 --json version'
# allowed: commands that never touch a server
check 0 'adb version'
check 0 'adb --version'
check 0 'adb2 --adb2-version'
check 0 'adb help'
# allowed: adb only as text, not as a command
check 0 'grep -rn adb docs'
check 0 'cat docs/research/adb-protocol.md'
check 0 'gh issue create --title "adb devices hangs"'
check 0 'cargo build -p adb2-cli'
check 0 'bench/run.sh'
check 0 'ls ../adb2-wt'
check 0 'gh pr create --body "fixes a hang
adb devices
hangs forever"'
check 0 "git commit -F - <<'EOF'
adb devices no longer hangs
EOF"
check 2 'cd /tmp
adb devices'
check 2 "cat <<EOF
text
EOF
adb shell ls"
exit $fail
