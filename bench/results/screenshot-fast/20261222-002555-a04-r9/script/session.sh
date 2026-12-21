#!/usr/bin/env bash
# perf-auditor session, PR #171 round 9 (head 10a272c), USB A04 on the shared server 5146.
# Env: ANDROID_ADB_SERVER_PORT, SERIAL, OUT, SHOTS, W (worktree), ADB2_AGENT_DIR, STATEROOT. ROUNDS (13), WARM_N (12).
set -euo pipefail
: "${ANDROID_ADB_SERVER_PORT:?}" "${SERIAL:?}" "${OUT:?}" "${SHOTS:?}" "${W:?}" "${ADB2_AGENT_DIR:?}" "${STATEROOT:?}"
[ "$ANDROID_ADB_SERVER_PORT" != 5037 ] || exit 2
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL ADB2_NO_BACKGROUND ADB2_STATE_DIR XDG_STATE_HOME
export ADB=/Users/tronglb/Library/Android/sdk/platform-tools/adb ADB2=$W/target/release/adb2
export ADB2_STOCK_ADB=$ADB
HERE=$(cd "$(dirname "$0")" && pwd)
ROUNDS=${ROUNDS:-13} WARM_N=${WARM_N:-12}
a() { "$ADB" -s "$SERIAL" "$@"; }
mkdir -p "$OUT" "$SHOTS" "$STATEROOT"
AGENT_SHA=$(shasum -a 256 "$ADB2_AGENT_DIR/adb2-agent-aarch64-linux-android" | cut -c1-12)
export AGENT_PATH=/data/local/tmp/adb2-agent-$AGENT_SHA
{
  echo "date $(date -u +%FT%TZ)"
  echo "host $(sysctl -n machdep.cpu.brand_string) ncpu=$(sysctl -n hw.ncpu)"
  echo "transport USB 2.0 high speed (480 Mb/s), Samsung Galaxy A04 (SM-A045F), Android 14 / SDK $(a shell getprop ro.build.version.sdk | tr -d '\r'), abi $(a shell getprop ro.product.cpu.abi | tr -d '\r')"
  echo "server port $ANDROID_ADB_SERVER_PORT (shared USB server, not restarted)"
  echo "stock $("$ADB" version | head -2 | tr '\n' ' ') (also ADB2_STOCK_ADB for adb2's fallback)"
  echo "adb2 release build (profile.release lto=fat), sha256 $(shasum -a 256 "$ADB2" | cut -c1-16); agent sha256 $AGENT_SHA ($(stat -f %z "$ADB2_AGENT_DIR/adb2-agent-aarch64-linux-android") B, 16 KB aligned)"
  echo "git $(git -C "$W" rev-parse --short HEAD) ($(git -C "$W" status --short --untracked-files=no | wc -l | tr -d ' ') dirty tracked files)"
  echo "agent path $AGENT_PATH; fresh ADB2_STATE_DIR per block under $STATEROOT"
  echo "load1 at start $(sysctl -n vm.loadavg)"
  echo "screen $(a shell wm size | tr -d '\r')"
} > "$OUT/env.txt"

gate() {
  local st; st=$(a shell 'dumpsys power | grep -E "mWakefulness="; dumpsys window | grep -E "isKeyguardShowing=|mCurrentFocus="' | tr -d '\r' | tr -s ' \n' ' ')
  echo "gate $1: $st load1 $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
  echo "$st" | grep -q 'mWakefulness=Awake' && echo "$st" | grep -q 'isKeyguardShowing=false' \
    || { echo "gate $1 FAILED" | tee -a "$OUT/env.txt" >&2; exit 3; }
}
settle() {
  for i in $(seq 1 20); do
    a exec-out screencap > "$SHOTS/s1.raw"; sleep 1; a exec-out screencap > "$SHOTS/s2.raw"
    if cmp -s "$SHOTS/s1.raw" "$SHOTS/s2.raw"; then echo "$1 settled after $i tries" >> "$OUT/env.txt"; return; fi
  done
  echo "$1 NOT settled after 20 tries" >> "$OUT/env.txt"
}
for S in ${SCENES:-home settings}; do
  a shell 'input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; sleep 1'
  case $S in
    home) a shell 'input keyevent KEYCODE_HOME; sleep 3' ;;
    settings) a shell 'am start -W -a android.settings.SETTINGS >/dev/null 2>&1; sleep 3' ;;
  esac
  settle $S; gate "$S-start"
  python3 -I "$HERE/r9.py" "$OUT" "$SHOTS" "$S" "$ROUNDS" || echo "$S r9 rc=$?" >> "$OUT/env.txt"
  gate "$S-after-r9"
  # warm cell: the r5 runner unchanged (rotated stock / adb2 / pipe / stock_again), with an installed record
  export ADB2_STATE_DIR=$(mktemp -d "$STATEROOT/$S-warm-XXXX")
  "$ADB2" -s "$SERIAL" --json --via native screenshot -o "$SHOTS/$S-deploy.png" > "$SHOTS/$S-deploy.json"
  a shell "ls $AGENT_PATH" >/dev/null || { echo "deploy did not install the agent" | tee -a "$OUT/env.txt"; exit 5; }
  echo "$S warm deploy: $(cat "$SHOTS/$S-deploy.json")" >> "$OUT/env.txt"
  python3 -I "$HERE/runner_r5_warm.py" "$OUT" "$SHOTS" "$S" warm "$WARM_N" 2 || echo "$S warm runner rc=$?" >> "$OUT/env.txt"
  unset ADB2_STATE_DIR
  gate "$S-after-warm"
done
a shell 'input keyevent KEYCODE_HOME'
echo "load1 at end $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
echo "session done: $OUT"
