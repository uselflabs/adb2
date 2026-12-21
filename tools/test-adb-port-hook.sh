#!/bin/bash
# Regression test for .claude/hooks/guard-adb-port.sh: feeds PreToolUse JSON and checks the exit code
# (2 = blocked, 0 = allowed). Run: tools/test-adb-port-hook.sh
HOOK="$(cd "$(dirname "$0")/.." && pwd)/.claude/hooks/guard-adb-port.sh"
fail=0
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
ENVF=$TMP/env.sh; echo "export ANDROID_ADB_SERVER_PORT=5146" > "$ENVF"
UNEXPORTED=$TMP/unexported.sh; printf "%s\n" "# export ANDROID_ADB_SERVER_PORT=5131" "ANDROID_ADB_SERVER_PORT=5131" > "$UNEXPORTED"
NOPORT=$TMP/noport.sh; echo "export FOO=1" > "$NOPORT"
check() { # check <want-exit> <command>
  local want=$1 cmd=$2 got
  jq -n --arg c "$cmd" '{tool_input:{command:$c}}' | env -u ANDROID_ADB_SERVER_PORT -u ADB_SERVER_SOCKET "$HOOK" >/dev/null 2>&1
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
# review round 1 (PR #148): shell keywords, comments, global-option parsing, prefixes with flags
check 2 'for i in 1 2; do adb shell getprop sys.boot_completed; done'
check 2 'until adb shell getprop sys.boot_completed | grep -q 1; do sleep 1; done'
check 2 'while true; do adb devices; sleep 1; done'
check 2 'if adb devices; then echo y; fi'
check 2 'if true; then adb devices; fi'
check 2 '! adb devices'
check 2 '{ adb devices; }'
check 2 'cd /tmp  # go
adb devices'
check 2 'sleep 1 # settle
adb devices'
check 2 'echo ${x#a}; adb devices'
check 2 'ANDROID_ADB_SERVER_PORT=5131 adb -P5037 devices'
check 2 'ANDROID_ADB_SERVER_PORT=5037 adb shell echo -P 5140'
check 2 'ANDROID_ADB_SERVER_PORT=5131 adb -L tcp:localhost:5037 devices'
check 2 'ADB_SERVER_SOCKET=tcp:localhost:5037 adb devices'
check 2 'timeout -s KILL 5 adb devices'
check 2 'env -u FOO adb devices'
check 2 'nice -n 5 adb devices'
check 0 'ANDROID_ADB_SERVER_PORT=5131 for i in 1; do ANDROID_ADB_SERVER_PORT=5131 adb devices; done'
check 0 'until ANDROID_ADB_SERVER_PORT=5140 adb shell getprop sys.boot_completed | grep -q 1; do sleep 1; done'
check 0 'adb -P5140 devices'
check 0 'ANDROID_ADB_SERVER_PORT=5131 adb shell ps -P 1'
check 0 'ANDROID_ADB_SERVER_PORT=5131 adb logcat -P "/1000"'
check 0 'for p in 5155 5157; do ANDROID_ADB_SERVER_PORT=$p adb devices; done'
check 0 'ANDROID_ADB_SERVER_PORT="${PORT:-5131}" adb devices'
check 0 'export FOO=1 ANDROID_ADB_SERVER_PORT=5131; adb devices'
check 0 'echo hi # then run; adb devices'
check 0 "git commit -m 'note: run adb devices # later'"
# replay round (12k past commands): sourced env files, a non-5037 socket, unparsable input
check 0 "source $ENVF; adb -s X shell getprop"
check 0 ". $ENVF && adb devices"
check 2 "source $NOPORT; adb devices"
check 0 'env -i PATH=/x ADB_SERVER_SOCKET=localfilesystem:/adb2-no-sock ./target/debug/adb2 shell true'
check 2 'echo "unbalanced; adb devices'
# review round 2 (PR #148): heredoc-first stripping, $'..', unreadable source, non-exported vars, -P over a socket
check 2 "cat > notes.txt <<EOF
don't forget
EOF
adb devices # it's the shared server"
check 2 "cat > n <<EOF
don't forget
EOF
echo 'step # 2'; adb devices"
check 2 "printf %s \$'can\\'t'; adb devices"
check 2 "cat <<'MSG-END'
don't
MSG-END
adb devices"
check 2 "cat <<\\EOF
don't
EOF
adb devices"
check 2 '. "$HOME/.cargo/env"; adb devices'
check 2 'source /nonexistent/env.sh; adb devices'
check 2 'declare ANDROID_ADB_SERVER_PORT=5131; adb devices'
check 0 'declare -x ANDROID_ADB_SERVER_PORT=5131; adb devices'
check 2 "source $UNEXPORTED; adb devices"
check 2 'ADB_SERVER_SOCKET=tcp:localhost:5140 adb -P 5037 devices'
check 0 "cat <<A <<B
x
A
y
B
ANDROID_ADB_SERVER_PORT=5131 adb devices"
exit $fail
