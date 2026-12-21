#!/usr/bin/env bash
# Gated interleaved rounds for workloads whose bench/run.sh windows overlapped host noise (refs #6): per round, stock and
# adb2 alternate (order flips each round) on each workload. A round is kept only if, inside its own window, no rustc was
# seen by the 1 s watcher (RWATCH log) and every 5 s load1 sample (LOADLOG) stayed < GATE_MAX; otherwise it is renamed
# *.dirty and redone, until CLEAN rounds are kept (at most MAX_TRIES). Outputs are verified against stock first.
#   SERIAL=<s> PORT=<p> OUT=<dir> RWATCH=<file> LOADLOG=<file> CLEAN=6 bench/probes/signoff/gated_rounds.sh
set -uo pipefail
: "${SERIAL:?}" "${PORT:?}" "${OUT:?}" "${RWATCH:?}" "${LOADLOG:?}"
[ "$PORT" = 5037 ] && exit 2
export ANDROID_ADB_SERVER_PORT=$PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
CLEAN=${CLEAN:-6}; MAX_TRIES=${MAX_TRIES:-16}; GATE_MAX=${GATE_MAX:-5}
STOCK=adb; ADB2=target/release/adb2; T=/data/local/tmp/adb2-bench; FIX=bench/fixtures
R="$STOCK -s $SERIAL"; mkdir -p "$OUT"; TMP=$(mktemp -d)
BIG_SHA=$(shasum -a 256 "$FIX/big-100m.bin" | cut -d' ' -f1)
SMALL_SHA=$(cd "$FIX/small-1000" && cat $(ls | sort) | shasum -a 256 | cut -d' ' -f1)
$R shell "rm -rf $T; mkdir -p $T"; $R push "$FIX/big-100m.bin" $T/src.bin >/dev/null
# ---- verification (adb2 vs stock) ----
v() { if eval "$2" >/dev/null 2>&1; then echo "PASS $1"; else echo "FAIL $1"; fi; }
{ v x50     "[ \"\$($ADB2 -s $SERIAL shell getprop ro.product.model)\" = \"\$($R shell getprop ro.product.model)\" ]"
  v batch50 "[ \"\$($ADB2 -s $SERIAL shell 'for i in \$(seq 50); do getprop ro.product.model; done' | md5)\" = \"\$($R shell 'for i in \$(seq 50); do getprop ro.product.model; done' | md5)\" ]"
  v dumpsys "$ADB2 -s $SERIAL shell dumpsys window windows | grep -q 'Window #'"
  v push100m "$ADB2 -s $SERIAL push $FIX/big-100m.bin $T/big.bin && [ \"\$($R shell sha256sum $T/big.bin | cut -d' ' -f1)\" = $BIG_SHA ]"
  v pull100m "$ADB2 -s $SERIAL pull $T/src.bin $TMP/p.bin && cmp -s $TMP/p.bin $FIX/big-100m.bin"
  v push1000 "$R shell rm -rf $T/small; $ADB2 -s $SERIAL push $FIX/small-1000 $T/small && [ \"\$($R shell 'cd $T/small && cat \$(ls | sort) | sha256sum' | cut -d' ' -f1)\" = $SMALL_SHA ]"
} | tee "$OUT/verify.log"
rm -f "$TMP/p.bin"
grep -q FAIL "$OUT/verify.log" && { echo "verification failed" >&2; $R shell "rm -rf $T"; exit 1; }
# ---- gated rounds ----
W=( "x50|bash|1|3|for i in \$(seq 50); do %B -s $SERIAL shell getprop ro.product.model >/dev/null; done|"
    "batch50|N|1|5|%B -s $SERIAL shell 'for i in \$(seq 50); do getprop ro.product.model; done'|"
    "dumpsys|N|2|10|%B -s $SERIAL shell dumpsys window windows|"
    "push100m|N|0|2|%B -s $SERIAL push $FIX/big-100m.bin $T/big.bin|"
    "pull100m|N|0|2|%B -s $SERIAL pull $T/src.bin $TMP/p.bin|"
    "push1000|N|0|3|%B -s $SERIAL push $FIX/small-1000 $T/small|--prepare|$R shell rm -rf $T/small" )
kept=0; tries=0; : >"$OUT/rounds.txt"
while [ $kept -lt "$CLEAN" ] && [ $tries -lt "$MAX_TRIES" ]; do
  tries=$((tries + 1))
  for i in $(seq 120); do l=$(sysctl -n vm.loadavg | awk '{print $2}'); [ "$(pgrep -x rustc | wc -l | tr -d ' ')" = 0 ] && awk -v l=$l -v m=$GATE_MAX 'BEGIN{exit !(l<m)}' && break; sleep 5; done
  a=$(date +%T)
  for w in "${W[@]}"; do
    IFS='|' read -r name shell warm runs cmd extra1 extra2 <<<"$w"
    s=${cmd//%B/$STOCK}; c=${cmd//%B/$ADB2}; V=( "$s" "$c" ); [ $((tries % 2)) = 0 ] && V=( "$c" "$s" )
    if [ "$shell" = bash ]; then SH=(-S bash); else SH=(-N); fi
    if [ -n "$extra1" ]; then hyperfine "${SH[@]}" -w "$warm" -r "$runs" "$extra1" "$extra2" --export-json "$OUT/$name.t$tries.json" "${V[@]}" >>"$OUT/hyperfine.log" 2>&1
    else hyperfine "${SH[@]}" -w "$warm" -r "$runs" --export-json "$OUT/$name.t$tries.json" "${V[@]}" >>"$OUT/hyperfine.log" 2>&1; fi
  done
  b=$(date +%T); sleep 5   # let the 5 s load sampler cover the window end
  hits=$(awk -v a=$a -v b=$b '$1>=a && $1<=b' "$RWATCH" | wc -l | tr -d ' ')
  mx=$(awk -v a=$a -v b=$b '$1>=a && $1<=b {gsub(/[{}]/,""); if ($2>m) m=$2} END{print m+0}' "$LOADLOG")
  if [ "$hits" = 0 ] && awk -v l=$mx -v m=$GATE_MAX 'BEGIN{exit !(l<m)}'; then kept=$((kept + 1)); st=KEPT
  else st=DIRTY; for f in "$OUT"/*.t$tries.json; do mv "$f" "$f.dirty"; done; fi
  echo "try $tries $a-$b rustc-1s-hits=$hits max-load1=$mx $st" | tee -a "$OUT/rounds.txt"
done
$R shell "rm -rf $T"; rm -rf "$TMP"
echo "kept $kept of $tries tries" | tee -a "$OUT/rounds.txt"
