#!/usr/bin/env bash
# Benchmark an adb-compatible CLI (stock adb by default, or adb2) on the standard workload set.
# Every workload is VERIFIED once before it is timed (output compared with stock adb, or file
# hashes checked on the device). A workload that fails verification is recorded as <name>.na and
# skipped, so a fast no-op can never be reported as a speedup.
# Runs ONLY against a private adb server port (never 5037, which is shared machine-wide).
#
#   ADB_BENCH_SERIAL=emulator-5580 ADB_BENCH_PORT=5137 [ADB_BIN=target/release/adb2] [LABEL=adb2] bench/run.sh
#   BENCH_VERIFY_ONLY=1   run the verification step only (no timing)
#   BENCH_ALLOW_LOAD=1    don't abort when cargo/rustc are running on the host
#   ADB_BENCH_SESSION=<id>  REQUIRED. Export the SAME value for the stock run and the adb2 run you want compared;
#                         bench/showcase.py pairs runs only on equal session + device boot_id + stock binary + command.
#   ADB2_VIA_LOG          exported per workload during verification, naming a file. A binary that honours it appends
#                         `native` or `stock-adb` per invocation; the single distinct value is saved as <workload>.via
#                         (`unknown` if the file is missing or mixed; `stock` for the stock binary itself).
# Results: bench/results/<LABEL>/<timestamp>/ (hyperfine JSON, *.na, verify.log, SUMMARY.md)
set -uo pipefail
: "${ADB_BENCH_SERIAL:?set ADB_BENCH_SERIAL}"
: "${ADB_BENCH_SESSION:?set ADB_BENCH_SESSION (same value for the stock run and the adb2 run to compare)}"
PORT="${ADB_BENCH_PORT:-5137}"
[ "$PORT" = 5037 ] && { echo "refusing to bench on shared port 5037" >&2; exit 2; }
export ANDROID_ADB_SERVER_PORT=$PORT
S=$ADB_BENCH_SERIAL
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"   # all paths below are repo-relative so result JSON carries no machine paths
BIN="${ADB_BIN:-adb}"
STOCK="${STOCK_ADB:-adb}"
LABEL="${LABEL:-stock-adb}"
OUT=bench/results/$LABEL/$(date +%Y%m%d-%H%M%S)
FIX=bench/fixtures
T=/data/local/tmp/adb2-bench
mkdir -p "$OUT" "$FIX"
A="$BIN -s $S"          # binary under test
R="$STOCK -s $S"        # stock reference, used for verification only

if [ -z "${BENCH_ALLOW_LOAD:-}" ] && pgrep -x rustc >/dev/null; then
  echo "rustc is running on the host: timings would be polluted (set BENCH_ALLOW_LOAD=1 to override)" >&2; exit 3
fi

# fixtures (gitignored)
[ -f "$FIX/big-100m.bin" ] || dd if=/dev/urandom of="$FIX/big-100m.bin" bs=1m count=100 2>/dev/null
if [ ! -d "$FIX/small-1000" ]; then mkdir -p "$FIX/small-1000"; for i in $(seq 1 1000); do head -c 4096 /dev/urandom > "$FIX/small-1000/f$i"; done; fi
BIG_SHA=$(shasum -a 256 "$FIX/big-100m.bin" | cut -d' ' -f1)
SMALL_SHA=$(cd "$FIX/small-1000" && cat $(ls | sort) | shasum -a 256 | cut -d' ' -f1)

case $S in emulator-*) TRANSPORT="emulator TCP";; *:*) TRANSPORT="TCP/wifi";; *) TRANSPORT="USB ($($R get-devpath 2>/dev/null))";; esac
BIN_SHA=$(shasum -a 256 "$(command -v "$BIN")" | cut -d' ' -f1)
STOCK_SHA=$(shasum -a 256 "$(command -v "$STOCK")" | cut -d' ' -f1)
USB_LINK=""   # best effort, macOS only: link speed of the USB device with this serial; empty = unknown
case $TRANSPORT in USB*) USB_LINK=$(system_profiler SPUSBHostDataType 2>/dev/null | awk -v s="$S" 'BEGIN{RS=""} index($0,s) && /Link Speed/ {match($0,/Link Speed: [^\n]*/); print substr($0,RSTART+12,RLENGTH-12); exit}');; esac
{ echo "date: $(date -u +%FT%TZ)"; echo "bin: $BIN label: $LABEL"; "$BIN" version 2>&1 | head -2
  echo "serial: $S"; echo "transport: $TRANSPORT"; [ -n "$USB_LINK" ] && echo "usb-link: $USB_LINK"
  echo "session: $ADB_BENCH_SESSION"; echo "boot_id: $($R shell cat /proc/sys/kernel/random/boot_id | tr -d '\r')"
  echo "bin-sha256: $BIN_SHA"; echo "stock-sha256: $STOCK_SHA"
  echo "android: $($R shell getprop ro.build.version.release)"; echo "uptime: $($R shell cat /proc/uptime | cut -d' ' -f1)s"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"; } > "$OUT/env.txt"
$R shell "rm -rf $T; mkdir -p $T"

# --- verification helpers: each returns 0 if the binary under test produced the right result ---
# same_stdout CMD: CMD must start with $BIN; it is re-run with $STOCK in its place. Candidate must exit 0.
same_stdout() {
  [ "${1#"$BIN "}" != "$1" ] || { echo "same_stdout: command does not start with \$BIN: $1"; return 1; }
  local cand; cand=$(eval "$1" 2>/dev/null) || return 1
  [ "$cand" = "$(eval "$STOCK ${1#"$BIN "}" 2>/dev/null)" ]
}
exit0()       { eval "$1" >/dev/null 2>&1; }
dev_sha()     { $R shell "sha256sum $1" | cut -d' ' -f1; }

verify() { # name check_expression; also records <name>.via from ADB2_VIA_LOG (see header)
  local rc=0 vl; vl=$(mktemp); export ADB2_VIA_LOG=$vl
  eval "$2" >>"$OUT/verify.log" 2>&1 || rc=1
  unset ADB2_VIA_LOG
  if [ "$BIN_SHA" = "$STOCK_SHA" ]; then echo stock > "$OUT/$1.via"
  elif [ "$(sort -u "$vl" | wc -l | tr -d ' ')" = 1 ]; then sort -u "$vl" > "$OUT/$1.via"
  else echo unknown > "$OUT/$1.via"; fi
  rm -f "$vl"
  if [ $rc = 0 ]; then echo "PASS $1" >>"$OUT/verify.log"; return 0; fi
  echo "FAIL $1" >>"$OUT/verify.log"; echo "verification failed: $2" > "$OUT/$1.na"; return 1
}
bench() { # name warmup runs command [extra hyperfine args...]
  local n=$1 w=$2 r=$3 c=$4; shift 4
  [ -n "${BENCH_VERIFY_ONLY:-}" ] && return 0
  hyperfine -N --export-json "$OUT/$n.json" -w "$w" -r "$r" "$@" "$c" >>"$OUT/hyperfine.log" 2>&1 \
    || echo "hyperfine failed (non-zero exit during timing)" > "$OUT/$n.na"
}
benchsh() { # same as bench, but through bash (for loops/redirections)
  local n=$1 w=$2 r=$3 c=$4; shift 4
  [ -n "${BENCH_VERIFY_ONLY:-}" ] && return 0
  hyperfine -S bash --export-json "$OUT/$n.json" -w "$w" -r "$r" "$@" "$c" >>"$OUT/hyperfine.log" 2>&1 \
    || echo "hyperfine failed (non-zero exit during timing)" > "$OUT/$n.na"
}

# --- host only ---
verify h_version  "exit0 '$BIN version'"                     && bench h_version 3 30 "$BIN version"
verify h_devices  "same_stdout '$BIN devices'"              && bench h_devices 3 30 "$BIN devices"
# --- one round trip ---
verify d_shell_true    "[ \"\$($A shell 'true; echo \$?')\" = 0 ]" && bench d_shell_true 3 30 "$A shell true"
verify d_getprop       "same_stdout '$A shell getprop ro.product.model'" && bench d_getprop 3 30 "$A shell getprop ro.product.model"
verify d_exec_out_true "[ \"\$($A exec-out 'true; echo ok')\" = ok ]" && bench d_exec_out_true 3 30 "$A exec-out true"
# --- 50 sequential calls vs one batched shell ---
verify d_shell_x50     "same_stdout '$A shell getprop ro.product.model'" \
  && benchsh d_shell_x50 1 5 "for i in \$(seq 50); do $A shell getprop ro.product.model >/dev/null; done"
verify d_shell_batch50 "same_stdout \"$A shell 'for i in \\\$(seq 50); do getprop ro.product.model; done'\"" \
  && bench d_shell_batch50 1 10 "$A shell 'for i in \$(seq 50); do getprop ro.product.model; done'"
# --- bulk transfer (verified by hashes) ---
verify d_push_100m "$A push $FIX/big-100m.bin $T/big.bin >/dev/null && [ \"\$(dev_sha $T/big.bin)\" = $BIG_SHA ]" \
  && bench d_push_100m 1 5 "$A push $FIX/big-100m.bin $T/big.bin"
verify d_pull_100m "$R push $FIX/big-100m.bin $T/big.bin >/dev/null && $A pull $T/big.bin $OUT/pulled.bin >/dev/null && cmp -s $OUT/pulled.bin $FIX/big-100m.bin" \
  && bench d_pull_100m 1 5 "$A pull $T/big.bin $OUT/pulled.bin"
verify d_push_1000x4k "$R shell rm -rf $T/small; $A push $FIX/small-1000 $T/small >/dev/null && [ \"\$($R shell 'cd $T/small && cat \$(ls | sort) | sha256sum' | cut -d' ' -f1)\" = $SMALL_SHA ]" \
  && bench d_push_1000x4k 1 5 "$A push $FIX/small-1000 $T/small" --prepare "$R shell rm -rf $T/small"
# --- agent-typical ---
verify d_screencap "$A exec-out screencap -p > $OUT/s.png && [ \"\$(head -c 8 $OUT/s.png | xxd -p)\" = 89504e470d0a1a0a ]" \
  && benchsh d_screencap 1 10 "$A exec-out screencap -p > $OUT/s.png"
verify d_pm_list "diff <($A shell pm list packages | sort) <($R shell pm list packages | sort) >/dev/null" \
  && bench d_pm_list 1 10 "$A shell pm list packages"
verify d_uidump "$A exec-out uiautomator dump /dev/tty | grep -q '<hierarchy'" \
  && bench d_uidump 1 5 "$A exec-out uiautomator dump /dev/tty"
verify d_dumpsys_window "$A shell dumpsys window windows | grep -q 'Window #'" \
  && bench d_dumpsys_window 1 10 "$A shell dumpsys window windows"

rm -f "$OUT/pulled.bin" "$OUT/s.png"
$R shell "rm -rf $T"
grep -c PASS "$OUT/verify.log" | xargs echo "verified:"; grep FAIL "$OUT/verify.log" || true
[ -z "${BENCH_VERIFY_ONLY:-}" ] && python3 -I bench/summarize.py "$OUT" | tee "$OUT/SUMMARY.md"
exit 0
