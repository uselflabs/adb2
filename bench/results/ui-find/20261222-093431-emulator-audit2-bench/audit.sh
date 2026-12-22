#!/bin/bash
# PR #181 perf audit: stock1 -> adb2a -> stock2 -> adb2b, load1 + qemu sampled through every case.
# Derived from bench/probes/ui-find/run.sh (same recipes, runs, warmups); adds a second adb2 arm,
# a wrapped cold arm for adb2, the wrapper's own cost, and schedstat CPU for the idle helper.
# Usage: audit.sh [bench|idle|all]
set -uo pipefail
MODE=${1:-all}; N8=${N8:-8}; N30=${N30:-30}; N100=${N100:-100}; TAG=${TAG:-emulator-audit2}
ROOT=<repo>; cd "$ROOT" || exit 1
A2=$ROOT/target/release/adb2; ADB=$(command -v adb); export SERIAL=emulator-5576
export ANDROID_ADB_SERVER_PORT=5144 ADB_USB=0
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
# cargo, rustc, clippy, nextest, and test binaries (target/*/deps/*)
builds() { ps -axo command= | awk '$1 ~ /(^|\/)(cargo|rustc|clippy-driver|cargo-clippy|cargo-nextest|nextest)$/ || $1 ~ /\/target\/.*\/deps\//' | wc -l | tr -d ' '; }
load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
[ "$(builds)" = 0 ] || { echo "build or test running"; exit 3; }
L=$(load1); awk -v l="$L" 'BEGIN{exit !(l<8)}' || { echo "load1 $L >= 8"; exit 3; }
OUT=$ROOT/bench/results/ui-find/$(date +%Y%m%d-%H%M%S)-$TAG-$MODE
mkdir -p "$OUT"/{stock1,adb2a,stock2,adb2b,cmds}; cp "$0" "$OUT/audit.sh"; cp "$(dirname "$0")/RULE.md" "$OUT/"
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE
F=/data/local/tmp/adb2-audit181-$$.xml
smp() { while :; do echo "$(date +%s) $(load1) qemu=$(pgrep -f qemu-system | wc -l | tr -d ' ') builds=$(builds)"; sleep 1; done; }
smp > "$OUT/load.samples" & SMP=$!
cleanup() {
  kill $SMP 2>/dev/null
  "$A2" -s $SERIAL ui release >/dev/null 2>&1
  "$ADB" -s $SERIAL shell "rm -f $F" >/dev/null 2>&1
  if [ -s "$STATE/secret" ]; then
    d=/data/local/tmp/adb2-ui-$(shasum -a 256 "$STATE/secret" | cut -c1-8)
    "$ADB" -s $SERIAL shell "rm -rf $d"; echo "removed device dir $d" > "$OUT/cleanup.txt"
  fi
  rm -rf "$STATE"
}
trap cleanup EXIT
fail() { echo "VERIFY FAILED: $*" | tee -a "$OUT/FAILED.txt"; exit 6; }

{ echo "date: $(date -u +%FT%TZ)"; echo "transport: emulator TCP, server port 5144"
  echo "adb-sha256: $(shasum -a 256 "$ADB" | cut -d' ' -f1)"; echo "adb2-sha256: $(shasum -a 256 "$A2" | cut -d' ' -f1)"
  echo "adb2: $("$A2" --adb2-version)"; echo "git: $(git rev-parse HEAD), $(git status --porcelain -- . ':!bench/results' | wc -l | tr -d ' ') uncommitted paths"
  echo "boot_id: $("$ADB" -s $SERIAL shell cat /proc/sys/kernel/random/boot_id)"
  echo "device uptime/load: $("$ADB" -s $SERIAL shell 'cat /proc/uptime /proc/loadavg; df /data | tail -1' | tr '\n' ' ')"
  echo "host load: $(sysctl -n vm.loadavg)"; echo "qemu:"; pgrep -fl qemu-system | sed -E 's/.*(-port [0-9]+).*/  \1/'; } > "$OUT/env.txt"

export FIND_TEXT="Search Settings"
"$ADB" -s $SERIAL shell am start -W -a android.settings.SETTINGS >/dev/null; sleep 5
mk() { printf '#!/bin/bash\n%s\n' "$2" > "$OUT/cmds/$1.sh"; chmod +x "$OUT/cmds/$1.sh"; }
mk stock-dump "$ADB -s \"\$SERIAL\" shell uiautomator dump $F >/dev/null; $ADB -s \"\$SERIAL\" exec-out cat $F"
mk stock-find "$ADB -s \"\$SERIAL\" shell uiautomator dump $F >/dev/null; $ADB -s \"\$SERIAL\" exec-out cat $F | xmllint --xpath \"//node[@text='\$FIND_TEXT']/@bounds\" - 2>/dev/null"
mk stock-pass "exec $ADB -s \"\$SERIAL\" exec-out uiautomator dump /dev/tty"
mk adb2-dump  "exec $A2 -s \"\$SERIAL\" ui dump --via agent"
mk adb2-cold  "exec $A2 -s \"\$SERIAL\" ui dump"
mk adb2-find  "exec $A2 -s \"\$SERIAL\" ui find --via agent --text \"\$FIND_TEXT\""
mk adb2-pass  "exec $A2 -s \"\$SERIAL\" exec-out uiautomator dump /dev/tty"
mk bash-true "exec /usr/bin/true"

mark() { echo "$(date +%s) $1 $2 $3 $(load1) builds=$(builds)" >> "$OUT/marks.txt"; }   # epoch dir case start|end load1
HF() { local n=$1 d=$2 prep=$3 r=$4 w=$5; shift 5; local x=(); [ -n "$prep" ] && x=(--prepare "$prep")
  mark "$d" "$n" start
  hyperfine -N -w "$w" -r "$r" ${x[@]+"${x[@]}"} --export-json "$OUT/$d/$n.json" --output null -n "$n" "$@" >> "$OUT/hyperfine.log" 2>&1 || echo "hyperfine failed $d/$n" >> "$OUT/FAILED.txt"
  mark "$d" "$n" end; python3 -I bench/probes/ui-find/line.py "$OUT/$d/$n.json" "$d $n"; }
SV() { local n=$1 d=$2; shift 2; mark "$d" "$n" start
  python3 -I bench/probes/ui-find/serve_bench.py "$A2" $SERIAL 5144 "$1" "$2" "$3" "$OUT/$d/$n.json" "$4" || echo "serve failed $d/$n" >> "$OUT/FAILED.txt"; mark "$d" "$n" end; }
rel() { "$A2" -s $SERIAL ui release >/dev/null 2>&1; }

verify() { # tag: helper output bracketed by stock, cmp, and route proof
  local t=$1 V=$OUT/via.log k
  rel; "$OUT/cmds/stock-dump.sh" > "$OUT/v.dump.A"; "$OUT/cmds/stock-pass.sh" > "$OUT/v.pass.A"; "$OUT/cmds/stock-find.sh" > "$OUT/v.find.A"
  : > "$V"; ADB2_VIA_LOG=$V "$OUT/cmds/adb2-cold.sh" > "$OUT/v.cold.H"; grep -qx agent "$V" || fail "$t cold route"
  : > "$V"; ADB2_VIA_LOG=$V "$OUT/cmds/adb2-dump.sh" > "$OUT/v.dump.H"; [ "$(sort -u "$V")" = agent ] || fail "$t warm route"
  : > "$V"; ADB2_VIA_LOG=$V "$OUT/cmds/adb2-pass.sh" > "$OUT/v.pass.H"; grep -qx ui-helper "$V" || fail "$t pass route"
  : > "$V"; ADB2_VIA_LOG=$V "$OUT/cmds/adb2-find.sh" > "$OUT/v.find.H"; [ "$(sort -u "$V")" = agent ] || fail "$t find route"
  rel; "$OUT/cmds/stock-dump.sh" > "$OUT/v.dump.B"; "$OUT/cmds/stock-pass.sh" > "$OUT/v.pass.B"
  cp "$OUT/v.dump.A" "$OUT/v.cold.A"; cp "$OUT/v.dump.B" "$OUT/v.cold.B"
  for k in cold dump pass; do cmp -s "$OUT/v.$k.H" "$OUT/v.$k.A" || cmp -s "$OUT/v.$k.H" "$OUT/v.$k.B" || fail "$t $k differs from stock before and after"; done
  python3 -I - "$OUT/v.find.H" "$OUT/v.find.A" <<'PY' || fail "$t find bounds"
import re, sys
mine = sorted(l.split("\t")[2] for l in open(sys.argv[1]).read().splitlines())
ref = sorted("%s,%s,%s,%s" % m for m in re.findall(r'bounds="\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]"', open(sys.argv[2]).read()))
sys.exit(0 if mine and mine == ref else 1)
PY
  echo "$t: cold, dump, pass cmp-equal to stock ($(wc -c < "$OUT/v.dump.H" | tr -d ' ') bytes); find bounds equal xmllint; routes agent/ui-helper" | tee -a "$OUT/verify.txt"
}
dev() { echo "$(date +%s) after=$1 $("$ADB" -s $SERIAL shell 'cat /proc/loadavg; df /data | tail -1' | tr '\n' ' ') host=$(load1)" >> "$OUT/device.txt"; }
# first call: no helper, no jar on the device, new secret; removes only the dir of the secret it retires
printf '%s\n' '#!/bin/bash' "$A2 -s $SERIAL ui release >/dev/null 2>&1" "if [ -s $STATE/secret ]; then d=\$(shasum -a 256 $STATE/secret | cut -c1-8); $ADB -s $SERIAL shell rm -rf /data/local/tmp/adb2-ui-\$d; fi" "rm -rf $STATE; mkdir -p $STATE" > "$OUT/cmds/fresh.sh"; chmod +x "$OUT/cmds/fresh.sh"
summary() { {
  echo "# PR #181 audit, emulator TCP"; echo "failed: $(cat "$OUT/FAILED.txt" 2>/dev/null || echo none)"
  for p in "stock1 stock2 --max-drift 15" "adb2a adb2b --max-drift 15" "stock1 adb2a" "stock1 adb2b" "stock2 adb2a" "stock2 adb2b"; do set -- $p; echo; echo "## $p"; python3 -I bench/compare.py "$OUT/$1" "$OUT/$2" ${3:+$3 $4}; echo "exit: $?"; done
  } > "$OUT/SUMMARY.md"; }
stock_block() { rel
  HF ui_dump "$1" "" $N8 1 "$OUT/cmds/stock-dump.sh"; HF ui_dump_cold "$1" "" $N8 1 "$OUT/cmds/stock-dump.sh"
  HF ui_find "$1" "" $N8 1 "$OUT/cmds/stock-find.sh"; HF ui_pass_tty "$1" "" $N8 1 "$OUT/cmds/stock-pass.sh"
  SV ui_dump_serve "$1" ui.dump stock $N8 1; }
adb2_block() { rel; local R="$A2 -s $SERIAL ui release"
  HF ui_dump_cold "$1" "$R" $N8 0 "$OUT/cmds/adb2-cold.sh"          # wrapped, like stock's arm
  HF ui_dump_cold_direct "$1" "$R" $N8 0 "$A2 -s $SERIAL ui dump"   # as run.sh does it
  "$A2" -s $SERIAL ui dump >/dev/null
  HF ui_dump "$1" "" $N30 5 "$OUT/cmds/adb2-dump.sh"; HF ui_dump_direct "$1" "" $N30 5 "$A2 -s $SERIAL ui dump --via agent"
  HF ui_find "$1" "" $N30 5 "$OUT/cmds/adb2-find.sh"; HF ui_pass_tty "$1" "" $N30 5 "$OUT/cmds/adb2-pass.sh"
  SV ui_dump_serve "$1" ui.dump agent $N100 5; SV ui_find_serve "$1" ui.find agent $N100 5; rel
  : > "$OUT/via.first"; ADB2_VIA_LOG=$OUT/via.first HF ui_dump_first_call "$1" "$OUT/cmds/fresh.sh" $N8 0 "$OUT/cmds/adb2-cold.sh"; echo "$1 first-call routes: $(sort "$OUT/via.first" | uniq -c | tr '\n' ' ')" >> "$OUT/verify.txt"
  "$A2" -s $SERIAL ui dump >/dev/null; HF ui_dump_fresh40 "$1" "" 40 0 "$OUT/cmds/adb2-dump.sh"   # a new helper, no warm-up
  HF host_true "$1" "" $N100 10 /usr/bin/true; HF host_bash_true "$1" "" $N100 10 "$OUT/cmds/bash-true.sh"; HF host_adb2_version "$1" "" $N100 10 "$A2 --adb2-version"; rel; }

if [ "$MODE" = dump ]; then   # targeted: the ui_dump row, plus the first 40 calls of a fresh helper with no warm-up
  sb() { rel; HF ui_dump "$1" "" 8 1 "$OUT/cmds/stock-dump.sh"; }
  ab() { rel; "$A2" -s $SERIAL ui dump >/dev/null; HF ui_dump_fresh40 "$1" "" 40 0 "$OUT/cmds/adb2-dump.sh"
    HF ui_dump "$1" "" 30 5 "$OUT/cmds/adb2-dump.sh"; HF ui_dump_direct "$1" "" 30 5 "$A2 -s $SERIAL ui dump --via agent"
    HF host_adb2_version "$1" "" 100 10 "$A2 --adb2-version"; rel; }
  verify before; sb stock1; ab adb2a; sb stock2; ab adb2b; summary; verify after; echo "results: $OUT"; exit 0
fi
if [ "$MODE" != idle ]; then
  verify before
  dev start; stock_block stock1; dev stock1; adb2_block adb2a; dev adb2a; stock_block stock2; dev stock2; adb2_block adb2b; dev adb2b
  summary
  verify after
fi
if [ "$MODE" != bench ]; then
  { rel; "$A2" -s $SERIAL ui dump >/dev/null
    PID=$("$ADB" -s $SERIAL shell "for p in /proc/[0-9]*; do grep -l '[d]ev.adb2.ui.UiHelper' \$p/cmdline 2>/dev/null; done" | head -1 | tr -dc 0-9)
    [ -n "$PID" ] || { echo "NO HELPER PID"; exit 7; }
    # utime+stime ticks, and ns on cpu summed over live threads
    cpu() { "$ADB" -s $SERIAL shell "cat /proc/$PID/stat; cat /proc/$PID/task/*/schedstat" | awk 'NR==1{sub(/.*\) /,"");split($0,a," ");t=a[12]+a[13];next}{n+=$1}END{printf "%d %.1f",t,n/1e6}'; }
    thr() { "$ADB" -s $SERIAL shell "for t in /proc/$PID/task/*; do echo \$(cat \$t/comm) \$(cat \$t/schedstat); done" | awk -v w="$1" '{print "  thread",w,$0}' >> "$OUT/idle-threads.txt"; }
    win() { thr "$1-start"; mark idle "$1" start; echo "$1 t=0 ticks/cpu_ms: $(cpu)"; for i in 1 2 3 4 5 6; do sleep 5; echo "$1 t=$((i*5))s ticks/cpu_ms: $(cpu) load1 $(load1)"; done; mark idle "$1" end; thr "$1-end"; }
    echo "helper pid $PID"; win held1; win held2
    "$A2" -s $SERIAL ui dump --ttl 1 >/dev/null; LAST=$(date +%s); sleep 4; win dropped1; win dropped2; win dropped3
    while :; do st=$("$ADB" -s $SERIAL shell "[ -d /proc/$PID ] && echo alive || echo gone"); [ "$st" = alive ] || break; [ $(($(date +%s)-LAST)) -gt 420 ] && break; sleep 2; done
    echo "TTL exit: $st $(($(date +%s)-LAST)) s after the last request (polled every 2 s)"; } 2>&1 | tee "$OUT/idle.txt"
fi
echo "results: $OUT"
