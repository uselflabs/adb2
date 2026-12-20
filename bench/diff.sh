#!/usr/bin/env bash
# Strict differential suite: run each case with the binary under test and with stock adb against the
# SAME private adb server, capture stdout, stderr and exit status to files, compare with cmp.
# (bench/run.sh same_stdout is not enough: $(...) strips trailing newlines, drops stderr and ignores
# stock's exit status.) Runs ONLY on private ports 5130-5199, never 5037 (shared machine-wide).
#
#   DIFF_SERIAL=emulator-5574 DIFF_PORT=5141 DIFF_EMPTY_PORT=5143 \
#     [ADB_BIN=target/release/adb2 LABEL=adb2-xxx] [STOCK_ADB=adb] [DIFF_USB=1] bench/diff.sh
#   DIFF_SERIAL      REQUIRED. Must be visible as "device" on DIFF_PORT. Servers only auto-scan emulator
#                    consoles up to 5584 (adb ports 5555-5585, client/transport_emulator.cpp:51), so start
#                    the emulator on a console <= 5584 BEFORE running (the script waits up to 60 s).
#   DIFF_PORT        REQUIRED, 5130-5199. If nothing listens there the script starts a server (ADB_USB=0
#                    unless DIFF_USB=1, for a real phone) and stops it at exit; a pre-existing server is
#                    left running.
#   DIFF_EMPTY_PORT  REQUIRED, 5130-5199, != DIFF_PORT. Device-less server for the "no device" case; nothing
#                    may already listen there; killed at exit only if this script started it. Hidden from
#                    USB with ADB_USB=0 (client/main.cpp:143 calls usb_init() unless ADB_USB=0, getenv at
#                    adb.cpp:1257-1258; ADB_LIBUSB does not hide devices, transport_usb.cpp:178-188), from
#                    emulators with ADB_LOCAL_TRANSPORT_MAX_PORT=5554 (transport_emulator.cpp:55-63) and
#                    from mDNS with ADB_MDNS=0 (client/mdns_utils.cpp:78). Citations pin android-17.0.0_r2.
#   LABEL            Result label. Stock runs (ADB_BIN unset or == STOCK_ADB) must use a label starting
#                    with "stock" (default "stock"); any other binary needs an explicit label NOT starting
#                    with "stock".
#   DIFF_ALLOW_SKIP=1  without it any SKIP makes the run exit 3 (a skipped case hides regressions).
#   DIFF_CONSOLE_PORT  emulator console port (default: from DIFF_SERIAL emulator-N). The multi-device
#                    case forces a 2nd transport with `adb connect 127.0.0.1:<console+1>`, disconnected at exit.
#   DIFF_FAKE_PORT / DIFF_DOWN_PORT  optional (default EMPTY+1 / EMPTY+2, must be 5130-5199 and unused):
#                    a failing fake server (bench/probes/fake_adb_server.py) for the unauthorized/offline
#                    error texts, and a port with no server for "devices starts the server" (stock
#                    banner). Servers started on DOWN_PORT are killed at exit.
# For a non-stock binary the native-eligible cases (shell*, exec-out*, devices*, sockenv/lflag/pflag/tflag) must also log
# `native` via ADB2_VIA_LOG, so serving them by falling back to stock is a FAIL, not a PASS.
# Every case has a STOCK ORACLE (expected rc/output of stock itself); if stock does not behave as
# expected (device vanished, wrong server) the case is INVALID and counts as a failure, so two binaries
# failing identically can never be a PASS.
# Cases: shell true | exit 7 | stderr | stdin pipe (real pipe) | binary exec-out of a fixed fixture |
#        devices | devices -l | bad serial | no device | multiple devices |
#        exec-out: quoting, 3 MiB, stdin ignored (`read -t 1` with a pipe on stdin), screencap PNG header (first
#        33 bytes), bad serial / no device / multiple devices / unauthorized / offline (rc 255) | devices on an
#        empty server, `devices -x` (usage, stock's text), `devices` with the server down (banner) |
#        multi-arg quoting (`shell echo 'a b'`) | 3 MiB output | server selection via ADB_SERVER_SOCKET,
#        -L, -P (each run with ANDROID_ADB_SERVER_PORT pointing at the EMPTY server, so a binary that
#        picks the wrong precedence sees no device) | -t <transport id>.
# The fixture is created once (bench/fixtures/diff-4096.bin, gitignored) and pushed once per run.
# Result: bench/results/diff-<LABEL>/<timestamp>-<pid>/{results.tsv,SUMMARY.md,env.txt,<case>/ for non-PASS}
# Exit: 0 all PASS | 1 any FAIL/INVALID | 2 usage | 3 SKIP present | 4 setup failure.
set -uo pipefail
# Caller environment must not leak into either side: ANDROID_SERIAL would turn "no device" into
# "device not found" yet still PASS on both; the socket/address vars could bypass the port guard.
unset ANDROID_SERIAL ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ADB2_JSON ADB2_STOCK_ADB ADB2_PASSTHROUGH_DEPTH
usage() { echo "$1" >&2; exit 2; }
[ -n "${DIFF_SERIAL:-}" ] || usage "set DIFF_SERIAL"
[ -n "${DIFF_PORT:-}" ] || usage "set DIFF_PORT (5130-5199)"
[ -n "${DIFF_EMPTY_PORT:-}" ] || usage "set DIFF_EMPTY_PORT (5130-5199; the no-device case is mandatory)"
PORT=$DIFF_PORT; EMPTY=$DIFF_EMPTY_PORT
for p in "$PORT" "$EMPTY"; do
  [[ $p =~ ^[0-9]+$ ]] || usage "port must be numeric: '$p'"
  p=$((10#$p)); { [ "$p" -ge 5130 ] && [ "$p" -le 5199 ]; } || usage "port $p outside the private range 5130-5199"
done
PORT=$((10#$PORT)); EMPTY=$((10#$EMPTY))
[ "$EMPTY" -ne "$PORT" ] || usage "DIFF_EMPTY_PORT must differ from DIFF_PORT"
S=$DIFF_SERIAL
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
BIN="${ADB_BIN:-adb}"
STOCK="${STOCK_ADB:-adb}"
for b in "$BIN" "$STOCK"; do command -v "$b" >/dev/null 2>&1 || usage "not executable: $b"; done
if [ -z "${ADB_BIN:-}" ] || [ "$BIN" = "$STOCK" ]; then
  LABEL="${LABEL:-stock}"; case $LABEL in stock*) ;; *) usage "stock run: LABEL '$LABEL' must start with 'stock'";; esac
else
  [ -n "${LABEL:-}" ] || usage "set an explicit LABEL for a non-stock ADB_BIN"
  case $LABEL in stock*) usage "LABEL '$LABEL' must not start with 'stock' for a non-stock binary";; esac
fi
# Ownership probe, fail closed: is anything accepting connections on a port?
if command -v lsof >/dev/null 2>&1; then
  listening() { lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1; }
elif command -v nc >/dev/null 2>&1; then
  listening() { nc -z -w 1 127.0.0.1 "$1" >/dev/null 2>&1; }
else usage "need lsof or nc to prove port ownership"; fi
listening "$EMPTY" && usage "something already listens on $EMPTY; refusing (would kill a server we did not start)"

OUT=bench/results/diff-$LABEL/$(date +%Y%m%d-%H%M%S)-$$
FIX=bench/fixtures; FIXF=$FIX/diff-4096.bin; FIX3=$FIX/diff-3m.bin
DEV=/data/local/tmp/adb2-diff
WORK=$(mktemp -d)
mkdir -p "$OUT" "$FIX"
[ -f "$FIXF" ] || head -c 4096 /dev/urandom > "$FIXF"
[ -f "$FIX3" ] || head -c 3145728 /dev/urandom > "$FIX3"
CONSOLE=${DIFF_CONSOLE_PORT:-${S#emulator-}}
STARTED_EMPTY=0; STARTED_MAIN=0; CONNECTED=""

# tmo SECONDS CMD...: bounded run; a failed exec is rc 127 (plain perl would exit 0 = false PASS).
tmo() { local t=$1; shift; perl -e 'alarm shift; exec @ARGV or do { print STDERR "exec failed: $!\n"; exit 127 }' "$t" "$@"; }
R() { ANDROID_ADB_SERVER_PORT=$PORT tmo 60 "$STOCK" "$@"; }
E() { ANDROID_ADB_SERVER_PORT=$EMPTY tmo 60 "$STOCK" "$@"; }
cleanup() {
  trap - EXIT
  [ -n "$CONNECTED" ] && ANDROID_ADB_SERVER_PORT=$PORT tmo 15 "$STOCK" disconnect "$CONNECTED" >/dev/null 2>&1
  ANDROID_ADB_SERVER_PORT=$PORT tmo 15 "$STOCK" -s "$S" shell "rm -rf $DEV" >/dev/null 2>&1
  [ "$STARTED_EMPTY" = 1 ] && ANDROID_ADB_SERVER_PORT=$EMPTY tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  [ "$STARTED_MAIN" = 1 ] && ANDROID_ADB_SERVER_PORT=$PORT tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  [ -n "${FAKE_PID:-}" ] && kill "$FAKE_PID" >/dev/null 2>&1
  [ -n "${DOWN:-}" ] && ! [ "$DOWN" = "$PORT" ] && listening "$DOWN" && ANDROID_ADB_SERVER_PORT=$DOWN tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  rm -rf "$WORK"
}
trap cleanup EXIT
trap 'exit 130' INT; trap 'exit 143' TERM
die() { echo "$1" >&2; exit 4; }

# Start servers with stock first so "daemon not running" chatter never lands in a captured stream.
if ! listening "$PORT"; then
  ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=$([ "${DIFF_USB:-}" = 1 ] && echo 1 || echo 0) \
    tmo 60 "$STOCK" start-server >/dev/null 2>&1 || die "start-server on $PORT failed"
  STARTED_MAIN=1
fi
ANDROID_ADB_SERVER_PORT=$EMPTY ADB_USB=0 ADB_LOCAL_TRANSPORT_MAX_PORT=5554 ADB_MDNS=0 \
  tmo 60 "$STOCK" start-server >/dev/null 2>&1 || die "start-server on $EMPTY failed"
STARTED_EMPTY=1
count_devices() { # PORTFN -> number of attached devices; fails if `devices` fails
  local o; o=$("$@" devices) || return 1; printf '%s\n' "$o" | awk 'NR>1 && $2=="device"{n++} END{print n+0}'; }
FAKE=${DIFF_FAKE_PORT:-$((EMPTY+1))}; DOWN=${DIFF_DOWN_PORT:-$((EMPTY+2))}
for p in "$FAKE" "$DOWN"; do
  [[ $p =~ ^[0-9]+$ ]] && [ "$p" -ge 5130 ] && [ "$p" -le 5199 ] || usage "fake/down port '$p' outside 5130-5199"
  [ "$p" -ne "$PORT" ] && [ "$p" -ne "$EMPTY" ] || usage "fake/down port $p collides with DIFF_PORT/DIFF_EMPTY_PORT"
  listening "$p" && usage "something already listens on $p; refusing"
done
[ "$FAKE" -ne "$DOWN" ] || usage "DIFF_FAKE_PORT must differ from DIFF_DOWN_PORT"
FAKE_PID=""
python3 bench/probes/fake_adb_server.py "$FAKE" >/dev/null 2>&1 & FAKE_PID=$!
for _ in $(seq 1 50); do listening "$FAKE" && break; sleep 0.1; done
listening "$FAKE" || die "fake adb server did not start on $FAKE"
EMPTY_N=$(count_devices E) || die "devices on $EMPTY failed"
[ "$EMPTY_N" = 0 ] || die "server on $EMPTY is not empty ($EMPTY_N devices)"
# A transport left by a previously killed run would fake the multi-device case.
[[ $CONSOLE =~ ^[0-9]+$ ]] && R disconnect "127.0.0.1:$((CONSOLE+1))" >/dev/null 2>&1
for _ in $(seq 1 30); do R devices 2>/dev/null | awk -v s="$S" '$1==s && $2=="device"{f=1} END{exit !f}' && break; sleep 2; done
R devices 2>/dev/null | awk -v s="$S" '$1==s && $2=="device"{f=1} END{exit !f}' || die "$S is not a 'device' on port $PORT (start the emulator first; console <= 5584)"

R -s "$S" shell "rm -rf $DEV; mkdir -p $DEV" >/dev/null || die "device dir setup failed"
R -s "$S" push "$FIXF" $DEV/fixture.bin >/dev/null 2>&1 || die "fixture push failed"
R -s "$S" push "$FIX3" $DEV/fixture3m.bin >/dev/null 2>&1 || die "3 MiB fixture push failed"
[ "$(R -s "$S" shell "sha256sum $DEV/fixture3m.bin" | cut -d' ' -f1)" = "$(shasum -a 256 "$FIX3" | cut -d' ' -f1)" ] || die "3 MiB fixture hash mismatch on device"
FIX_SHA=$(shasum -a 256 "$FIXF" | cut -d' ' -f1)
[ "$(R -s "$S" shell "sha256sum $DEV/fixture.bin" | cut -d' ' -f1)" = "$FIX_SHA" ] || die "fixture hash mismatch on device"

sha() { shasum -a 256 "$(command -v "$1")" | cut -d' ' -f1; }
{ echo "date: $(date -u +%FT%TZ)"; echo "label: $LABEL"; echo "git: $(git rev-parse HEAD)"
  echo "bin: $BIN sha256 $(sha "$BIN")"; tmo 15 "$BIN" version 2>&1 | head -2
  echo "stock: $STOCK sha256 $(sha "$STOCK")"; tmo 15 "$STOCK" version 2>&1 | head -2
  echo "serial: $S port: $PORT empty-port: $EMPTY usb: ${DIFF_USB:-0}"
  echo "fixture sha256: $FIX_SHA"; } > "$OUT/env.txt"

# XENV: optional space separated "NAME=value" words added to the environment of both runs of the next case
# (reset by run_case). CMPHEAD: compare only the first N bytes of stdout (screencap output is not stable).
XENV=; CMPHEAD=
# capture DIR PORT STDINMODE BIN ARGS... : writes DIR/{out,err,rc}. STDINMODE: null | pipe-hi.
capture() {
  local d=$1 port=$2 in=$3 bin=$4; shift 4
  if [ "$in" = pipe-hi ]; then
    printf 'hi\n' | ( [ -z "$XENV" ] || export $XENV; export ADB2_VIA_LOG="$d/via"; ANDROID_ADB_SERVER_PORT=$port tmo 60 "$bin" "$@" > "$d/out" 2> "$d/err" )
  else
    ( [ -z "$XENV" ] || export $XENV; export ADB2_VIA_LOG="$d/via"; ANDROID_ADB_SERVER_PORT=$port tmo 60 "$bin" "$@" < /dev/null > "$d/out" 2> "$d/err" )
  fi
  echo $? > "$d/rc"
}

# oracle NAME STOCKDIR: 0 if stock itself behaved as this case expects (prints reason otherwise).
oracle() {
  local n=$1 d=$2 rc; rc=$(cat "$d/rc")
  local want=0
  case $n in shell-exit7) want=7;; bad-serial|no-device|multi-device|devices-badusage|shell-unauth|shell-offline) want=1;;
    exec-out-nosuch|exec-out-nodevice|exec-out-multi|exec-out-unauth|exec-out-offline|stale-exec-out) want=255;; esac
  [ "$rc" = "$want" ] || { echo "stock rc=$rc want $want"; return 1; }
  case $n in
    shell-stderr) cmp -s "$d/err" <(printf 'x\n') || { echo "stock stderr not exactly x\\n"; return 1; };;
    shell-stdin-pipe) cmp -s "$d/out" <(printf 'hi\n') || { echo "stock stdout not exactly hi\\n"; return 1; };;
    shell-multiarg) cmp -s "$d/out" <(printf 'a b\n') || { echo "stock stdout not exactly 'a b\\n'"; return 1; };;
    shell-3mb) cmp -s "$d/out" "$FIX3" || { echo "stock stdout is not the 3 MiB fixture"; return 1; };;
    sockenv-shell|lflag-shell|pflag-shell|tflag-shell) cmp -s "$d/out" <(printf 'ok\n') || { echo "stock stdout not exactly ok\\n"; return 1; };;
    exec-out-binary) cmp -s "$d/out" "$FIXF" || { echo "stock stdout is not the fixture"; return 1; };;
    devices|devices-l|sockenv-devices|lflag-devices|pflag-devices) grep -q "^$S[[:space:]]" "$d/out" || { echo "stock list lacks $S"; return 1; };;
    devices-empty) cmp -s "$d/out" <(printf 'List of devices attached\n\n') || { echo "stock output is not header + blank line"; return 1; };;
    devices-badusage) grep -q "adb devices \[-l\]" "$d/err" || { echo "stock stderr lacks usage"; return 1; };;
    stale-devices|stale-exec-out) grep -q "doesn't match this client" "$d/err" || { echo "stock stderr lacks the version mismatch message"; return 1; };;
    tflag-exec-out) cmp -s "$d/out" <(printf 'ok\n') || { echo "stock stdout not exactly ok\\n"; return 1; };;
    devices-down) grep -q "daemon not running" "$d/err" || { echo "stock stderr lacks the daemon banner"; return 1; };;
    exec-out-3mb) cmp -s "$d/out" "$FIX3" || { echo "stock stdout is not the 3 MiB fixture"; return 1; };;
    exec-out-quote) cmp -s "$d/out" <(printf "a b c'd \$HOME\n") || { echo "stock stdout not exactly the quoted words"; return 1; };;
    exec-out-stdin) cmp -s "$d/out" <(printf 'got=\n') || { echo "stock stdout not exactly got= (stdin must not reach the device)"; return 1; };;
    exec-out-png) [ "$(head -c 8 "$d/out" | xxd -p)" = 89504e470d0a1a0a ] || { echo "stock stdout lacks the PNG signature"; return 1; };;
    exec-out-nosuch|shell-nosuch) grep -q "not found" "$d/err" || { echo "stock stderr lacks 'not found'"; return 1; };;
    exec-out-nodevice) grep -q "no devices/emulators found" "$d/err" || { echo "stock stderr lacks 'no devices/emulators found'"; return 1; };;
    exec-out-multi) grep -q "more than one" "$d/err" || { echo "stock stderr lacks 'more than one'"; return 1; };;
    exec-out-unauth|shell-unauth) grep -q "^error: device unauthorized\.\|^adb: device unauthorized\." "$d/err" || { echo "stock stderr lacks 'device unauthorized.'"; return 1; };;
    exec-out-offline|shell-offline) grep -q "device offline" "$d/err" || { echo "stock stderr lacks 'device offline'"; return 1; };;
    bad-serial) grep -q "not found" "$d/err" || { echo "stock stderr lacks 'not found'"; return 1; };;
    no-device) grep -q "no devices/emulators found" "$d/err" || { echo "stock stderr lacks 'no devices/emulators found'"; return 1; };;
    multi-device) grep -q "more than one" "$d/err" || { echo "stock stderr lacks 'more than one'"; return 1; };;
  esac
  return 0
}

: > "$OUT/results.tsv"
FAILS=0
# run_case NAME PORT STDINMODE ARGS...
run_case() {
  local name=$1 port=$2 in=$3; shift 3
  local d="$WORK/$name"; mkdir -p "$d/a" "$d/s"
  capture "$d/a" "$port" "$in" "$BIN" "$@"
  capture "$d/s" "$port" "$in" "$STOCK" "$@"
  local bad="" why status
  for f in out err rc; do
    if [ "$f" = out ] && [ -n "$CMPHEAD" ]; then
      cmp -s <(head -c "$CMPHEAD" "$d/a/out") <(head -c "$CMPHEAD" "$d/s/out") || bad="$bad out(first ${CMPHEAD}B)"
    else cmp -s "$d/a/$f" "$d/s/$f" || bad="$bad $f"; fi
  done
  if [ "$(cat "$d/a/rc")" = 142 ] || [ "$(cat "$d/s/rc")" = 142 ]; then bad="$bad TIMEOUT(rc142)"; fi
  # Native-eligible cases must be served by adb2 itself: a wrong server or device choice would
  # otherwise fall back to stock and still produce identical bytes. Stock ignores ADB2_VIA_LOG.
  if [ "$BIN" != "$STOCK" ]; then
    case $name in shell-true|shell-exit7|shell-stderr|shell-stdin-pipe|shell-multiarg|shell-3mb|sockenv-shell|lflag-shell|pflag-shell|tflag-shell|exec-out-*|tflag-exec-out|devices|devices-l|devices-empty|sockenv-devices|lflag-devices|pflag-devices)
      [ "$(cat "$d/a/via" 2>/dev/null)" = native ] || bad="$bad NOT-NATIVE(via=$(tr '\n' ',' < "$d/a/via" 2>/dev/null))";;
    esac
  fi
  if ! why=$(oracle "$name" "$d/s"); then status=INVALID; bad="$bad ORACLE($why)"
  elif [ -n "$bad" ]; then status=FAIL; else status=PASS; fi
  if [ "$status" = PASS ]; then
    printf 'PASS\t%s\tstock rc=%s out=%sB err=%sB\n' "$name" "$(cat "$d/s/rc")" "$(wc -c < "$d/s/out" | tr -d ' ')" "$(wc -c < "$d/s/err" | tr -d ' ')" >> "$OUT/results.tsv"
  else
    printf '%s\t%s\tdiffers in:%s (stock rc=%s, bin rc=%s)\n' "$status" "$name" "$bad" "$(cat "$d/s/rc")" "$(cat "$d/a/rc")" >> "$OUT/results.tsv"
    mkdir -p "$OUT/$name"; cp -R "$d/a" "$OUT/$name/bin"; cp -R "$d/s" "$OUT/$name/stock"
    printf '%s\n' "$@" > "$OUT/$name/argv"; FAILS=$((FAILS+1))
  fi
  XENV=; CMPHEAD=
}
skip() { printf 'SKIP\t%s\t%s\n' "$1" "$2" >> "$OUT/results.tsv"; }

N=null
run_case shell-true       "$PORT" $N -s "$S" shell true
run_case shell-exit7      "$PORT" $N -s "$S" shell 'exit 7'
run_case shell-stderr     "$PORT" $N -s "$S" shell 'echo x >&2'
run_case shell-stdin-pipe "$PORT" pipe-hi -s "$S" shell cat
run_case exec-out-binary  "$PORT" $N -s "$S" exec-out cat $DEV/fixture.bin
run_case exec-out-3mb     "$PORT" $N -s "$S" exec-out cat $DEV/fixture3m.bin
run_case exec-out-quote   "$PORT" $N -s "$S" exec-out echo 'a b' "c'd" '$HOME'
run_case exec-out-stdin   "$PORT" pipe-hi -s "$S" exec-out 'read -t 1 x; echo got=$x'
CMPHEAD=33 run_case exec-out-png "$PORT" $N -s "$S" exec-out screencap -p
run_case shell-multiarg   "$PORT" $N -s "$S" shell echo 'a b'
run_case shell-3mb        "$PORT" $N -s "$S" shell cat $DEV/fixture3m.bin
XENV=ADB_SERVER_SOCKET=tcp:127.0.0.1:$PORT
run_case sockenv-shell    "$EMPTY" $N -s "$S" shell echo ok
run_case lflag-shell      "$EMPTY" $N -L tcp:$PORT -s "$S" shell echo ok
run_case pflag-shell      "$EMPTY" $N -P $PORT -s "$S" shell echo ok
TID=$(R -s "$S" transport-id 2>/dev/null)
if [[ $TID =~ ^[0-9]+$ ]]; then run_case tflag-shell "$PORT" $N -t "$TID" shell echo ok
else skip tflag-shell "could not get a transport id from stock"; fi
run_case devices          "$PORT" $N devices
run_case devices-l        "$PORT" $N devices -l
XENV=ADB_SERVER_SOCKET=tcp:127.0.0.1:$PORT
run_case sockenv-devices  "$EMPTY" $N devices
run_case lflag-devices    "$EMPTY" $N -L tcp:$PORT devices -l
run_case pflag-devices    "$EMPTY" $N -P $PORT devices
run_case bad-serial       "$PORT" $N -s no-such-serial-xyz shell true
run_case no-device        "$EMPTY" $N shell true
run_case devices-empty    "$EMPTY" $N devices
run_case devices-badusage "$PORT" $N devices -x
run_case exec-out-nosuch  "$PORT" $N -s no-such-serial-xyz exec-out true
run_case exec-out-nodevice "$EMPTY" $N exec-out true
run_case exec-out-unauth  "$FAKE" $N -s unauth-dev exec-out true
run_case exec-out-offline "$FAKE" $N -s offline-dev exec-out true
run_case shell-unauth     "$FAKE" $N -s unauth-dev shell true
run_case shell-offline    "$FAKE" $N -s offline-dev shell true
# `devices` with no server: stock starts one and prints its banner; adb2 must hand over and match.
# Each side gets a down server (killed in between); servers hide USB/emulators/mDNS like the empty one.
down_case() {
  local d="$WORK/devices-down"; mkdir -p "$d/a" "$d/s"
  local dxe="ADB_USB=0 ADB_LOCAL_TRANSPORT_MAX_PORT=5554 ADB_MDNS=0"
  ANDROID_ADB_SERVER_PORT=$DOWN tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  XENV=$dxe capture "$d/a" "$DOWN" $N "$BIN" devices
  ANDROID_ADB_SERVER_PORT=$DOWN tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  XENV=$dxe capture "$d/s" "$DOWN" $N "$STOCK" devices
  ANDROID_ADB_SERVER_PORT=$DOWN tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  local bad="" why status
  for f in out err rc; do cmp -s "$d/a/$f" "$d/s/$f" || bad="$bad $f"; done
  if [ "$BIN" != "$STOCK" ] && [ "$(cat "$d/a/via" 2>/dev/null)" != stock-adb ]; then
    bad="$bad WRONG-VIA(want stock-adb, got $(tr '\n' ',' < "$d/a/via" 2>/dev/null))"; fi
  if ! why=$(oracle devices-down "$d/s"); then status=INVALID; bad="$bad ORACLE($why)"
  elif [ -n "$bad" ]; then status=FAIL; else status=PASS; fi
  if [ "$status" = PASS ]; then printf 'PASS\tdevices-down\tstock rc=%s out=%sB err=%sB\n' "$(cat "$d/s/rc")" "$(wc -c < "$d/s/out" | tr -d ' ')" "$(wc -c < "$d/s/err" | tr -d ' ')" >> "$OUT/results.tsv"
  else printf '%s\tdevices-down\tdiffers in:%s\n' "$status" "$bad" >> "$OUT/results.tsv"; mkdir -p "$OUT/devices-down"; cp -R "$d/a" "$OUT/devices-down/bin"; cp -R "$d/s" "$OUT/devices-down/stock"; FAILS=$((FAILS+1)); fi
}
down_case
# A server of another version: stock kills and restarts it. adb2 must notice (host:version) before any
# device request and hand the whole command to stock, so the stderr (kill message, banner) is identical.
stale_case() {
  local name=$1; shift
  local d="$WORK/$name"; mkdir -p "$d/a" "$d/s"
  local dxe="ADB_USB=0 ADB_LOCAL_TRANSPORT_MAX_PORT=5554 ADB_MDNS=0" side bin fp
  for side in a s; do
    bin=$BIN; [ $side = s ] && bin=$STOCK
    ANDROID_ADB_SERVER_PORT=$DOWN tmo 15 "$STOCK" kill-server >/dev/null 2>&1
    python3 bench/probes/fake_adb_server.py "$DOWN" stale >/dev/null 2>&1 & fp=$!
    for _ in $(seq 1 50); do listening "$DOWN" && break; sleep 0.1; done
    XENV=$dxe capture "$d/$side" "$DOWN" $N "$bin" "$@"
    kill "$fp" >/dev/null 2>&1
    ANDROID_ADB_SERVER_PORT=$DOWN tmo 15 "$STOCK" kill-server >/dev/null 2>&1
  done
  local bad="" why status
  for f in out err rc; do cmp -s "$d/a/$f" "$d/s/$f" || bad="$bad $f"; done
  if [ "$BIN" != "$STOCK" ] && [ "$(cat "$d/a/via" 2>/dev/null)" != stock-adb ]; then
    bad="$bad WRONG-VIA(want stock-adb, got $(tr '\n' ',' < "$d/a/via" 2>/dev/null))"; fi
  if ! why=$(oracle "$name" "$d/s"); then status=INVALID; bad="$bad ORACLE($why)"
  elif [ -n "$bad" ]; then status=FAIL; else status=PASS; fi
  if [ "$status" = PASS ]; then printf 'PASS\t%s\tstock rc=%s out=%sB err=%sB\n' "$name" "$(cat "$d/s/rc")" "$(wc -c < "$d/s/out" | tr -d ' ')" "$(wc -c < "$d/s/err" | tr -d ' ')" >> "$OUT/results.tsv"
  else printf '%s\t%s\tdiffers in:%s\n' "$status" "$name" "$bad" >> "$OUT/results.tsv"; mkdir -p "$OUT/$name"; cp -R "$d/a" "$OUT/$name/bin"; cp -R "$d/s" "$OUT/$name/stock"; FAILS=$((FAILS+1)); fi
}
stale_case stale-devices devices
stale_case stale-exec-out exec-out true
NDEV=$(count_devices R) || NDEV=0
if [ "$NDEV" -le 1 ] && [[ $CONSOLE =~ ^[0-9]+$ ]]; then
  # Same emulator over a second transport: `adb connect` to its adb port (console+1). Success is the
  # output text, not rc (adb connect exits 0 on failure).
  co=$(R connect "127.0.0.1:$((CONSOLE+1))" 2>&1)
  case $co in *"connected to"*) CONNECTED="127.0.0.1:$((CONSOLE+1))";; esac
  NDEV=$(count_devices R) || NDEV=0
fi
if [ "$NDEV" -gt 1 ]; then
  run_case multi-device   "$PORT" $N shell true
  run_case exec-out-multi "$PORT" $N exec-out true
  # with two devices attached, dropping -t would make this "more than one device"
  [[ $TID =~ ^[0-9]+$ ]] && run_case tflag-exec-out "$PORT" $N -t "$TID" exec-out echo ok
else
  skip tflag-exec-out "only $NDEV device attached and forcing a second transport failed"
  skip exec-out-multi "only $NDEV device attached and forcing a second transport failed"
  skip multi-device "only $NDEV device attached and forcing a second transport failed"
fi

PASS=$(grep -c '^PASS' "$OUT/results.tsv"); SK=$(grep -c '^SKIP' "$OUT/results.tsv"); INV=$(grep -c '^INVALID' "$OUT/results.tsv")
{ echo "# diff-$LABEL: $PASS PASS, $((FAILS-INV)) FAIL, $INV INVALID, $SK SKIP"; echo; echo '| result | case | detail |'; echo '|---|---|---|'
  awk -F'\t' '{printf "| %s | %s | %s |\n",$1,$2,$3}' "$OUT/results.tsv"; } > "$OUT/SUMMARY.md"
cat "$OUT/SUMMARY.md"; echo "results: $OUT"
[ "$FAILS" = 0 ] || exit 1
[ "$SK" = 0 ] || [ "${DIFF_ALLOW_SKIP:-}" = 1 ] || { echo "SKIP present and DIFF_ALLOW_SKIP!=1" >&2; exit 3; }
