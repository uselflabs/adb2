#!/usr/bin/env bash
# #73 slice 2: `uiautomator` through adb2 `shell` / `exec-out` while OUR UI helper holds the
# UiAutomation slot, compared with stock adb byte for byte (cmp).
#
#   PORT=51xx SERIAL=emulator-55xx [ADB2=path] [ADB=path] [OLD_ADB2=path of an adb2 built from main without
#   the passthrough] [OUT=dir] bench/probes/ui-passthrough/run.sh
#
# For each form: stock with no helper (A), our helper started, adb2 (H), helper released, stock again
# (B). stdout, stderr, exit status and the file the command writes must `cmp` equal to A or to B
# (the screen clock can tick between runs, so one of the two brackets has to match).
# Needs a private server on PORT (ADB_USB=0) and a device that is not being used by someone else.
set -u
: "${PORT:?}" "${SERIAL:?}"
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
ADB=${ADB:-adb}
ADB2=${ADB2:-$ROOT/target/release/adb2}
OUT=${OUT:-$ROOT/bench/results/ui-passthrough/$(date +%Y%m%d-%H%M%S)}
mkdir -p "$OUT"
export ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0 ANDROID_SERIAL=$SERIAL
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE
export ADB2_VIA_LOG=$OUT/via.log; : > "$ADB2_VIA_LOG"
trap '"$ADB2" ui release >/dev/null 2>&1; rm -rf "$STATE"' EXIT
FAILS=0
say() { echo "$*" | tee -a "$OUT/summary.txt"; }
: > "$OUT/summary.txt"
say "adb:  $($ADB version | head -1)"
say "adb2: $($ADB2 --version 2>&1 | head -1)  device: $SERIAL  port: $PORT"

# run <tag> <file-or-empty> <tool> <args...>: capture stdout, stderr, rc and the file's bytes
run() {
  local tag=$1 file=$2; shift 2
  "$@" > "$OUT/$tag.out" 2> "$OUT/$tag.err" < /dev/null; echo $? > "$OUT/$tag.rc"
  if [ -n "$file" ]; then
    $ADB shell cat "$file" > "$OUT/$tag.file" 2>/dev/null
    $ADB shell stat -c '"%a %U %G"' "$file" > "$OUT/$tag.mode" 2>/dev/null
    $ADB shell rm -f "$file" >/dev/null
  fi
}
same() { # same <name> <suffix> : H equals A or B
  local n=$1 s=$2
  if [ ! -e "$OUT/$n.H.$s" ]; then return; fi
  if cmp -s "$OUT/$n.H.$s" "$OUT/$n.A.$s"; then say "  $s: == stock-before"
  elif cmp -s "$OUT/$n.H.$s" "$OUT/$n.B.$s"; then say "  $s: == stock-after"
  else say "  $s: DIFFERS"; FAILS=$((FAILS+1)); fi
}
form() { # form <name> <file-or-empty> <word> <remote args...>
  local n=$1 file=$2 w=$3; shift 3
  say "== $n: $w $*"
  "$ADB2" ui release >/dev/null 2>&1
  [ -n "$file" ] && $ADB shell rm -f "$file" >/dev/null
  run "$n.A" "$file" $ADB "$w" "$@"
  "$ADB2" ui dump > /dev/null || { say "  helper did not start"; FAILS=$((FAILS+1)); return; }
  run "$n.H" "$file" "$ADB2" "$w" "$@"
  # FORCE_FAIL=1 proves the counter counts: it corrupts the adb2 output before the comparison
  [ -n "${FORCE_FAIL:-}" ] && echo corrupt >> "$OUT/$n.H.out"
  "$ADB2" ui release >/dev/null 2>&1
  run "$n.B" "$file" $ADB "$w" "$@"
  for s in out err rc file mode; do same "$n" "$s"; done
  say "  stdout bytes: $(wc -c < "$OUT/$n.H.out")  rc: $(cat "$OUT/$n.H.rc")"
}

form shell-nopath    /sdcard/window_dump.xml shell uiautomator dump
form shell-file      /sdcard/adb2-uipass.xml shell uiautomator dump /sdcard/adb2-uipass.xml
form shell-tty       ""                      shell uiautomator dump /dev/tty
form exec-nopath     /sdcard/window_dump.xml exec-out uiautomator dump
form exec-file       /sdcard/adb2-uipass.xml exec-out uiautomator dump /sdcard/adb2-uipass.xml
form exec-tty        ""                      exec-out uiautomator dump /dev/tty

# spellings File collapses, device nodes by another name, and a link to the helper's own stdout
form dslash1   /sdcard/adb2-uipass-d1.xml shell    uiautomator dump //sdcard/adb2-uipass-d1.xml
form dslash2   /sdcard/adb2-uipass-d2.xml exec-out uiautomator dump /sdcard//adb2-uipass-d2.xml
form dev-tty2  ""                         exec-out uiautomator dump //dev/tty
form dev-dot   ""                         exec-out uiautomator dump /./dev/tty
form proc-fd1  ""                         exec-out uiautomator dump //proc/self/fd/1
$ADB shell ln -s /proc/self/fd/1 /data/local/tmp/adb2-uipass-ln
form symlink   ""                         exec-out uiautomator dump /data/local/tmp/adb2-uipass-ln
$ADB shell rm -f /data/local/tmp/adb2-uipass-ln
# the mode of a file the command creates: 666 under /data/local/tmp (stock), 660 on /sdcard
form mode-tmp  /data/local/tmp/adb2-uipass-m.xml exec-out uiautomator dump /data/local/tmp/adb2-uipass-m.xml
form mode-sd   /sdcard/adb2-uipass-m.xml         exec-out uiautomator dump /sdcard/adb2-uipass-m.xml

say "== shell stdin: a pipe is left to stock (released first), /dev/null is served"
L=$OUT/via-stdin.log; : > "$L"
"$ADB2" ui dump >/dev/null
printf 'a\nb\n' | ADB2_VIA_LOG=$L "$ADB2" shell uiautomator dump /sdcard/adb2-uipass-s.xml > "$OUT/stdin-pipe.out" 2>&1
say "  pipe:      rc=$? route log: $(tr '\n' ' ' < "$L")"
: > "$L"; "$ADB2" ui dump >/dev/null
ADB2_VIA_LOG=$L "$ADB2" shell uiautomator dump /sdcard/adb2-uipass-s.xml > "$OUT/stdin-null.out" 2>&1 < /dev/null
say "  /dev/null: rc=$? route log: $(tr '\n' ' ' < "$L")"
$ADB shell rm -f /sdcard/adb2-uipass-s.xml

say "== no command: lines on stdin are run by the device shell (they may start uiautomator)"
SCRIPT='uiautomator dump /sdcard/adb2-uipass-i.xml\necho done\nexit\n'
"$ADB2" ui release >/dev/null 2>&1
printf "$SCRIPT" | $ADB shell > "$OUT/inter.A.out" 2> "$OUT/inter.A.err"; echo $? > "$OUT/inter.A.rc"
$ADB shell rm -f /sdcard/adb2-uipass-i.xml
"$ADB2" ui dump >/dev/null; : > "$L"
printf "$SCRIPT" | ADB2_VIA_LOG=$L "$ADB2" shell > "$OUT/inter.H.out" 2> "$OUT/inter.H.err"; echo $? > "$OUT/inter.H.rc"
$ADB shell rm -f /sdcard/adb2-uipass-i.xml
"$ADB2" ui release >/dev/null 2>&1
printf "$SCRIPT" | $ADB shell > "$OUT/inter.B.out" 2> "$OUT/inter.B.err"; echo $? > "$OUT/inter.B.rc"
$ADB shell rm -f /sdcard/adb2-uipass-i.xml
for s in out err rc; do same inter "$s"; done
say "  route log: $(tr '\n' ' ' < "$L")"

say "== a command that names uiautomator probes the device whether or not a marker exists"
"$ADB2" ui dump >/dev/null; find "$STATE" -maxdepth 1 -name 'ui-live.*' -delete; : > "$L"
ADB2_VIA_LOG=$L "$ADB2" exec-out uiautomator dump /dev/tty > "$OUT/nomarker.out" 2>&1
say "  helper alive, no marker file: rc=$? bytes=$(wc -c < "$OUT/nomarker.out") route log: $(tr '\n' ' ' < "$L")"
grep -q '^ui-helper$' "$L" || FAILS=$((FAILS+1))
if [ -n "${OLD_ADB2:-}" ]; then
  "$ADB2" ui release >/dev/null 2>&1; find "$STATE" -maxdepth 1 -name 'ui-live.*' -delete
  "$OLD_ADB2" ui dump >/dev/null; : > "$L"   # an older adb2's helper (another jar), no marker written
  ADB2_VIA_LOG=$L "$ADB2" exec-out uiautomator dump /dev/tty > "$OUT/oldhelper.out" 2>&1
  say "  older adb2's helper: rc=$? bytes=$(wc -c < "$OUT/oldhelper.out") route log: $(tr '\n' ' ' < "$L")"
  grep -q '^ui-release$' "$L" && [ "$(head -c 5 "$OUT/oldhelper.out")" = "<?xml" ] || FAILS=$((FAILS+1))
fi

say "== route log (one line per adb2 call that was served or released)"
sort "$ADB2_VIA_LOG" | uniq -c | tee -a "$OUT/summary.txt"

say "== other uiautomator forms while the helper is alive: slot released first, stock unchanged"
"$ADB2" ui dump >/dev/null
: > "$ADB2_VIA_LOG"
"$ADB2" shell uiautomator dump --compressed /sdcard/adb2-uipass-c.xml > "$OUT/compressed.out" 2> "$OUT/compressed.err"; echo $? > "$OUT/compressed.rc"
$ADB shell rm -f /sdcard/adb2-uipass-c.xml >/dev/null
say "  --compressed rc=$(cat "$OUT/compressed.rc") out=$(tr -d '\n' < "$OUT/compressed.out") (stock would be 137 with the slot held)"
[ "$(cat "$OUT/compressed.rc")" = 0 ] || FAILS=$((FAILS+1))
say "  route log: $(tr '\n' ' ' < "$ADB2_VIA_LOG")"
"$ADB2" ui dump >/dev/null && say "  ui dump after the release: ok (a fresh helper)" || { say "  ui dump after the release FAILED"; FAILS=$((FAILS+1)); }

say "== --via stock is the pure passthrough: the helper's slot makes stock die"
: > "$ADB2_VIA_LOG"
"$ADB2" --via stock shell uiautomator dump /sdcard/adb2-uipass-v.xml > "$OUT/via-stock.out" 2> "$OUT/via-stock.err"; echo $? > "$OUT/via-stock.rc"
$ADB shell rm -f /sdcard/adb2-uipass-v.xml >/dev/null
say "  rc=$(cat "$OUT/via-stock.rc") route log: $(tr '\n' ' ' < "$ADB2_VIA_LOG")"
[ "$(cat "$OUT/via-stock.rc")" != 0 ] || { say "  expected stock to be killed"; FAILS=$((FAILS+1)); }

say "== a foreign stock dump right after ui release"
"$ADB2" ui dump >/dev/null
"$ADB2" ui release; t0=$(python3 -c 'import time;print(time.time())')
$ADB shell uiautomator dump /sdcard/adb2-uipass-f.xml > "$OUT/foreign.out" 2>&1; rc=$?
t1=$(python3 -c 'import time;print(time.time())')
$ADB shell rm -f /sdcard/adb2-uipass-f.xml >/dev/null
say "  rc=$rc, $(python3 -c "print(round($t1-$t0,2))") s from the release to the end of the stock dump: $(tr -d '\n' < "$OUT/foreign.out")"
[ "$rc" = 0 ] || FAILS=$((FAILS+1))

say "== no helper: passthrough unchanged (adb2 vs stock, no marker)"
"$ADB2" ui release >/dev/null 2>&1; find "$STATE" -maxdepth 1 -name 'ui-live.*' -delete
: > "$ADB2_VIA_LOG"
run np.A "" $ADB shell uiautomator dump /dev/tty
run np.H "" "$ADB2" shell uiautomator dump /dev/tty
run np.B "" $ADB shell uiautomator dump /dev/tty
for s in out err rc; do same np "$s"; done
say "  route log: $(tr '\n' ' ' < "$ADB2_VIA_LOG")"
say "FAILS=$FAILS"
exit $((FAILS>0))
