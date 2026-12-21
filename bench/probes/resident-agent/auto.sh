#!/usr/bin/env bash
# `agent getprop` by default (ADR-0004 §1, #59): stock vs adb2 in --via auto with a resident hit vs
# adb2 in --via auto with no usable daemon (the stock-recipe fallback), same session, interleaved.
#   stock          adb -s S shell getprop P
#   auto_hit       adb2 -s S agent getprop P         daemon up and recorded: connect + one frame
#   cold_norecord  same command, no record for S     (a fresh host: no daemon was ever started)
#   cold_stale     same command, record restored before every run, daemon killed on the device (the
#                  first call after a TTL expiry / reboot; that miss then drops the record)
# The two cold commands are the fallback: the stock recipe through adb2's passthrough. Each
# hyperfine call has its own stock column (hyperfine -N, interleaved by round), so every ratio is
# per round.
# Verified before timing, with cmp on stdout: `getprop P`, several names, every property name the
# device has (chunks), the cold fallback, and `getprop` with no name (adb2 shell getprop, native).
# Property values of a phone are compared in temp files that are deleted at the end.
# Env: RA_PORT (5130-5199), RA_SERIAL, RA_DIST (dir with adb2 + adb2-agent-<triple>; default ./dist),
#      ROUNDS (10), RUNS (15), PROP (ro.build.id), LABEL (emulator | usb-a32), WAIT_MAX (900 s for
#      load1 < 5 and no rustc), ADB_USB (0; 1 for a phone).
# Leaves /data/local/tmp as it found it (only entries created by this run are removed).
# Result: bench/results/getprop-resident/<LABEL>-<ts>/ (hyperfine JSON, env.txt, summary.md).
set -euo pipefail
cd "$(dirname "$0")"
: "${RA_PORT:?}" "${RA_SERIAL:?}"
export ANDROID_ADB_SERVER_PORT=$RA_PORT; unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ADB_USB=${ADB_USB:-0} ADB_MDNS=0
ROUNDS=${ROUNDS:-10}; RUNS=${RUNS:-15}; PROP=${PROP:-ro.build.id}; LABEL=${LABEL:-emulator}; WAIT_MAX=${WAIT_MAX:-900}
S=$RA_SERIAL; DIST=$(cd "${RA_DIST:-./dist}" && pwd); A2=$DIST/adb2
R=$(pwd)/../../results/getprop-resident/$LABEL-$(date +%Y%m%d-%H%M%S); mkdir -p "$R"
STATE=$(mktemp -d); WORK=$(mktemp -d); export ADB2_STATE_DIR=$STATE ADB2_AGENT_DIR=$DIST
tmpls() { adb -s "$S" shell 'ls -A /data/local/tmp' | tr -d '\r' | LC_ALL=C sort; }
tmpls > "$WORK/tmp_before.txt"
cleanup() {
  "$A2" -s "$S" agent down >/dev/null 2>&1 || true
  tmpls > "$WORK/tmp_after.txt" 2>/dev/null || true
  # remove only what this run created
  LC_ALL=C comm -13 "$WORK/tmp_before.txt" "$WORK/tmp_after.txt" | while read -r f; do
    [ -n "$f" ] && adb -s "$S" shell "rm -rf '/data/local/tmp/$f'" </dev/null >/dev/null 2>&1
  done
  tmpls > "$WORK/tmp_final.txt" 2>/dev/null || true
  if cmp -s "$WORK/tmp_before.txt" "$WORK/tmp_final.txt"; then
    echo "/data/local/tmp restored: listing identical to before the run" >> "$R/env.txt"
  else
    echo "/data/local/tmp NOT restored ($(LC_ALL=C comm -13 "$WORK/tmp_before.txt" "$WORK/tmp_final.txt" | wc -l | tr -d ' ') extra entries)" >> "$R/env.txt"
  fi
  rm -rf "${STATE:?}" "${WORK:?}"
  LC_ALL=C find "$R" -type f -exec sed -i "" "s/$S/SERIAL/g" {} + 2>/dev/null || true
}
trap cleanup EXIT
load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
busy() { awk "BEGIN{exit !($(load1) >= 5)}" || pgrep -x rustc >/dev/null; }
waited=0; while busy && [ $waited -lt "$WAIT_MAX" ]; do sleep 15; waited=$((waited+15)); done
gate=met; busy && gate="NOT MET after ${WAIT_MAX}s (absolute ms inflated; use ratios)"
{ echo "date: $(date -u +%FT%TZ)"; echo "host: $(uname -sm) $(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
  echo "transport: $LABEL"; echo "quiet gate (load1<5, no rustc): $gate (waited ${waited}s)"
  echo "loadavg_start: $(sysctl -n vm.loadavg)"
  if [ "$LABEL" = emulator ]; then echo "device: $(adb -s "$S" shell 'echo $(getprop ro.product.model) sdk=$(getprop ro.build.version.sdk)' | tr -d '\r')"; else echo "device: $LABEL (details withheld)"; fi
  echo "adb: $(adb version | sed -n 2p)"; echo "adb2: $("$A2" --version 2>&1 | head -1)"
  echo "adb2 sha256: $(shasum -a 256 "$A2" | cut -c1-16)"; echo "rounds=$ROUNDS runs=$RUNS prop=$PROP"; } > "$R/env.txt"
fail() { echo "VERIFY FAIL: $*" | tee -a "$R/verify.txt"; exit 1; }
# --- daemon up
"$A2" --json -s "$S" agent up > "$R/up.json"; grep -q '"running":true' "$R/up.json" || { cat "$R/up.json"; exit 1; }
mkdir -p "$WORK/recbak"; cp "$STATE"/*.rec "$WORK/recbak/"
# --- verify with cmp (stdout), hit path
adb -s "$S" shell getprop "$PROP" | tr -d '\r' > "$WORK/want"
"$A2" -s "$S" agent getprop "$PROP" > "$WORK/got" 2> "$WORK/err"
cmp "$WORK/want" "$WORK/got" || fail "getprop $PROP differs"
[ ! -s "$WORK/err" ] || fail "a default-route hit wrote to stderr (stock writes nothing): $(cat "$WORK/err")"
"$A2" --json -s "$S" agent getprop "$PROP" | grep -q '"via":"agent"' || fail "the default call did not route via agent"
echo "ok: 'getprop $PROP': stock == adb2 default (resident hit; --json via agent), stdout cmp-identical and stderr empty" >> "$R/verify.txt"
adb -s "$S" shell 'getprop ro.product.model; getprop ro.build.version.sdk; getprop sys.boot_completed' | tr -d '\r' > "$WORK/want"
"$A2" -s "$S" agent getprop ro.product.model ro.build.version.sdk sys.boot_completed > "$WORK/got" 2> "$WORK/err"
cmp "$WORK/want" "$WORK/got" && [ ! -s "$WORK/err" ] || fail "three names differ or stderr not empty"
echo "ok: three names: stock == adb2 default (cmp)" >> "$R/verify.txt"
adb -s "$S" shell getprop | tr -d '\r' | sed -n 's/^\[\([^]]*\)\]: \[.*$/\1/p' | LC_ALL=C sort -u > "$WORK/keys"
nkeys=$(wc -l < "$WORK/keys" | tr -d ' ')
: > "$WORK/want"; : > "$WORK/got"; : > "$WORK/err_all"; nused=0
split -l 40 "$WORK/keys" "$WORK/chunk."
for c in "$WORK"/chunk.??; do
  # only names the one-shot accepts (init-legal); both sides get the same list
  grep -E '^[A-Za-z0-9._@:-]+$' "$c" | grep -vE '^-|^\.|\.$|\.\.' > "$c.ok" || true
  [ -s "$c.ok" ] || continue
  nused=$((nused + $(wc -l < "$c.ok")))
  script=$(sed 's/^/getprop /' "$c.ok" | paste -sd';' -)
  adb -s "$S" shell "$script" | tr -d '\r' > "$c.want"
  # shellcheck disable=SC2046
  "$A2" -s "$S" agent getprop $(cat "$c.ok") > "$c.got" 2>> "$WORK/err_all" || fail "agent getprop failed on a chunk"
  if ! cmp -s "$c.want" "$c.got"; then
    # a property may change between the two reads: read each name as stock, adb2, stock. If the
    # two stock reads differ it is volatile (logged by name, never by value); if they agree and
    # adb2 differs, that is a real difference
    while read -r n; do
      s1=$(adb -s "$S" shell getprop "$n" | tr -d '\r'); a=$("$A2" -s "$S" agent getprop "$n" 2>/dev/null); s2=$(adb -s "$S" shell getprop "$n" | tr -d '\r')
      if [ "$s1" = "$s2" ] && [ "$a" != "$s1" ]; then fail "property $n: adb2 differs from two agreeing stock reads"; fi
      [ "$s1" = "$s2" ] || echo "note: $n is volatile (two stock reads differ); not compared" >> "$R/verify.txt"
    done < "$c.ok"
    cp "$c.got" "$c.want"
  fi
  cat "$c.want" >> "$WORK/want"; cat "$c.got" >> "$WORK/got"
done
cmp "$WORK/want" "$WORK/got" || fail "the all-properties sweep differs"
[ ! -s "$WORK/err_all" ] || fail "the sweep wrote to stderr"
echo "ok: $nused of the device's $nkeys property names (chunks of 40; the rest are not legal getprop arguments): stock == adb2 default (cmp)" >> "$R/verify.txt"
adb -s "$S" shell getprop | tr -d '\r' > "$WORK/want"; "$A2" -s "$S" shell getprop | tr -d '\r' > "$WORK/got"
if cmp -s "$WORK/want" "$WORK/got"; then echo "ok: bare 'getprop' (no name; not an agent getprop form): stock == adb2 shell getprop, native (cmp)" >> "$R/verify.txt"
else echo "note: bare getprop differs between the two runs (a property changed in between)" >> "$R/verify.txt"; fi
# --- the cold fallback is stock, byte for byte, and says so in JSON
SD=$(adb -s "$S" shell "ps -A -o ARGS | grep '[a]db2-agent.*--listen'" | tr -d '\r' | sed -n 's#.*--listen \(/data/local/tmp/adb2-s-[0-9a-f]*\)/.*#\1#p' | head -1)
[ -n "$SD" ] || fail "cannot find this run's daemon"
PAT="[a]db2-agent.*--listen $SD/"
killd() { adb -s "$S" shell "pkill -f '$PAT'; true" >/dev/null 2>&1; for _ in $(seq 1 40); do adb -s "$S" shell "pgrep -f '$PAT'" >/dev/null 2>&1 || break; sleep 0.05; done; }
killd
adb -s "$S" shell getprop "$PROP" | tr -d '\r' > "$WORK/want"
"$A2" -s "$S" agent getprop "$PROP" > "$WORK/got" 2> "$WORK/err"
cmp "$WORK/want" "$WORK/got" && [ ! -s "$WORK/err" ] || fail "stale-record fallback differs or is not silent: $(cat "$WORK/err")"
# that miss found its socket gone and dropped the record (F6 of #133)
ls "$STATE"/*.rec >/dev/null 2>&1 && fail "a miss on a gone daemon kept its record"
cp "$WORK/recbak"/*.rec "$STATE/"
"$A2" --json -s "$S" agent getprop "$PROP" > "$R/fallback_stale.json"
grep -q '"via":"stock-adb"' "$R/fallback_stale.json" && grep -q '"fallback_reason"' "$R/fallback_stale.json" || fail "JSON fallback lacks via/fallback_reason"
grep -q 'no resident agent socket' "$R/fallback_stale.json" || fail "the stale-record reason does not name the socket"
sed -i "" 's/"values":{[^}]*}/"values":{"redacted":""}/' "$R/fallback_stale.json"
rm -f "${STATE:?}"/*.rec
"$A2" -s "$S" agent getprop "$PROP" > "$WORK/got" 2> "$WORK/err"
cmp "$WORK/want" "$WORK/got" && [ ! -s "$WORK/err" ] || fail "no-record fallback differs or is not silent"
echo "ok: stale record (first call drops it) and no record: stdout == stock (cmp), stderr empty; --json says via stock-adb + a fallback_reason (the stale one names the socket)" >> "$R/verify.txt"
if adb -s "$S" shell "pgrep -f '$PAT'" >/dev/null 2>&1; then fail "a miss started a daemon on the device"; fi
echo "ok: the default call started no daemon on a miss" >> "$R/verify.txt"
# --- rounds
for r in $(seq 1 "$ROUNDS"); do
  echo "round $r loadavg $(sysctl -n vm.loadavg) rustc=$(pgrep -x rustc | wc -l | tr -d ' ')" >> "$R/env.txt"
  rm -f "${STATE:?}"/*.rec; "$A2" -s "$S" agent up >/dev/null
  mkdir -p "$WORK/recbak"; cp "$STATE"/*.rec "$WORK/recbak/"
  SD=$(adb -s "$S" shell "ps -A -o ARGS | grep '[a]db2-agent.*--listen'" | tr -d '\r' | sed -n 's#.*--listen \(/data/local/tmp/adb2-s-[0-9a-f]*\)/.*#\1#p' | head -1)
  PAT="[a]db2-agent.*--listen $SD/"
  hyperfine -N --style none -w 3 -r "$RUNS" --export-json "$R/hit$r.json" \
    -n stock "adb -s $S shell getprop $PROP" -n auto_hit "$A2 -s $S agent getprop $PROP" >/dev/null 2>&1
  "$A2" --json -s "$S" agent getprop "$PROP" | grep -q '"via":"agent"' || fail "round $r: not a hit after the timing"
  killd
  # a miss drops a record whose socket is gone (F6 of #133), so every timed call starts from the
  # kept record: the cost of the first call after a daemon's idle TTL
  hyperfine -N --style none -w 3 -r "$RUNS" --prepare "cp $WORK/recbak/*.rec $STATE/" --export-json "$R/stale$r.json" \
    -n stock "adb -s $S shell getprop $PROP" -n cold_stale "$A2 -s $S agent getprop $PROP" >/dev/null 2>&1
  rm -f "${STATE:?}"/*.rec
  hyperfine -N --style none -w 3 -r "$RUNS" --export-json "$R/norec$r.json" \
    -n stock "adb -s $S shell getprop $PROP" -n cold_norecord "$A2 -s $S agent getprop $PROP" >/dev/null 2>&1
  if adb -s "$S" shell "pgrep -f '$PAT'" >/dev/null 2>&1; then fail "round $r: a cold call started a daemon"; fi
done
echo "ok: no cold call started a daemon (all rounds)" >> "$R/verify.txt"
echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$R/env.txt"
python3 -I auto_summary.py "$R" | tee "$R/summary.md"
