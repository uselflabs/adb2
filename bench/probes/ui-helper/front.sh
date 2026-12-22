#!/usr/bin/env bash
# Before a pixel round: wake, dismiss a keyguard that needs no credential, then say whether PKG's
# window is in front with no keyguard. Exit 1 with the reason (never a window title: on a phone
# that is screen content) when the round cannot count. Unknown state counts as not ready.
# usage: front.sh SERIAL PKG [check]     ("check": look only, change nothing)
set -uo pipefail
a() { adb -s "$1" shell "$2" 2>/dev/null; }
if [ "${3:-}" != check ]; then
  a "$1" 'input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard' >/dev/null
  sleep 1
fi
state=$(a "$1" 'dumpsys power | grep -m1 mWakefulness=; dumpsys activity activities | grep -i keyguardshowing; dumpsys window | grep -E "mCurrentFocus|mDreamingLockscreen|isKeyguardShowing"')
no() { echo "$1"; exit 1; }
[[ $state == *mWakefulness=Awake* ]] || no "the screen is not awake"
grep -qiE '(KeyguardShowing|mDreamingLockscreen)=true' <<<"$state" && no "a keyguard is showing"
grep -qiE 'KeyguardShowing=false' <<<"$state" || no "keyguard state unknown"
grep -qE "mCurrentFocus=Window\{[^ ]+ [^ ]+ $2/" <<<"$state" || no "the expected window is not in front"
