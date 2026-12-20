#!/usr/bin/env bash
# Agent-loop demo (issue #14): realistic agent flows, stock adb vs adb2 CLI vs adb2 serve, same session.
# Follows bench/run.sh conventions: private server port (refuses 5037), verification BEFORE timing
# (a verify round per flow and variant: every step checked, any failure aborts), result dir with env.txt.
#
#   ADB_BENCH_SERIAL=emulator-5576 ADB_BENCH_PORT=5145 ADB2_AGENT_DIR=<dir with adb2-agent-<triple>> \
#     [ADB_BIN=adb] [ADB2_BIN=target/release/adb2] [SETTINGS_REPEATS=12] [TRIAL_REPEATS=8] [LABEL=agent-loop] \
#     bench/agent-loop/run.sh
#   BENCH_VERIFY_ONLY=1   verification rounds only (no timed rounds)
#   ADB_BENCH_SESSION     session id recorded in env.txt (default: $CLAUDE_SESSION or "unset")
# Needs: cargo build --release -p adb2-cli --bins ; the agent built for the device ABI and copied
# to $ADB2_AGENT_DIR/adb2-agent-<triple>. Timing waits until no rustc runs and host load1 < 4
# (checked before every run, load recorded per run); it gives up after AGENT_LOOP_WAIT_S seconds (default 1200) and keeps the partial data.
# Output: bench/results/<LABEL>/<timestamp>/ (runs-*.jsonl, env.txt, SUMMARY.md)
set -uo pipefail
: "${ADB_BENCH_SERIAL:?set ADB_BENCH_SERIAL}"
: "${ADB2_AGENT_DIR:?set ADB2_AGENT_DIR}"
PORT="${ADB_BENCH_PORT:?set ADB_BENCH_PORT (5130-5199)}"
[ "$PORT" = 5037 ] && { echo "refusing to bench on shared port 5037" >&2; exit 2; }
[ "$PORT" -ge 5130 ] && [ "$PORT" -le 5199 ] || { echo "port must be in 5130-5199" >&2; exit 2; }
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=$PORT ADB_BENCH_SERIAL ADB2_AGENT_DIR
ROOT=$(cd "$(dirname "$0")/../.." && pwd); cd "$ROOT"
STOCK="${ADB_BIN:-adb}"; export ADB_BIN=$STOCK
export ADB2_BIN="${ADB2_BIN:-target/release/adb2}"
S=$ADB_BENCH_SERIAL; LABEL="${LABEL:-agent-loop}"
OUT=bench/results/$LABEL/$(date +%Y%m%d-%H%M%S); mkdir -p "$OUT"
R="$STOCK -s $S"
case $S in emulator-*) TRANSPORT="emulator TCP";; *) TRANSPORT="other (name it)";; esac
$R get-state >/dev/null 2>&1 || { echo "device $S not on server port $PORT" >&2; exit 2; }
dirty=$(git status --porcelain | { grep -v '^?? bench/results/' || true; } | wc -l | tr -d ' ')
# Privacy: only a device that says it is an emulator keeps its serial and property values in the
# result dir (fail closed: anything else, or a failed query, is physical).
qemu=$($R shell 'getprop ro.kernel.qemu; getprop ro.boot.qemu' </dev/null 2>/dev/null | tr -d '\r' | grep -c '^1$' || true)
if [ "${qemu:-0}" -ge 1 ]; then PHYSICAL=0; else PHYSICAL=1; export AGENT_LOOP_REDACT=1; fi
{ echo "date: $(date -u +%FT%TZ)"; echo "session: ${ADB_BENCH_SESSION:-${CLAUDE_SESSION:-unset}}"
  if [ $PHYSICAL = 1 ]; then echo "serial: <redacted>  server_port: $PORT  transport: physical (name it: USB 2/3, wifi)"
  else echo "serial: $S  server_port: $PORT  transport: $TRANSPORT"; fi
  echo "boot_id(device): $($R shell cat /proc/sys/kernel/random/boot_id | tr -d '\r')"
  echo "boot_id(host): $(sysctl -n kern.bootsessionuuid 2>/dev/null || cat /proc/sys/kernel/random/boot_id)"
  if [ $PHYSICAL = 1 ]; then echo "device: physical / $($R shell getprop ro.product.cpu.abi | tr -d '\r')"
  else echo "device: $($R shell getprop ro.product.model | tr -d '\r') / android $($R shell getprop ro.build.version.release | tr -d '\r') / $($R shell getprop ro.product.cpu.abi | tr -d '\r')"; fi
  echo "device uptime: $($R shell cat /proc/uptime | tr -d '\r')"
  echo "host: $(sysctl -n machdep.cpu.brand_string 2>/dev/null), loadavg(at start) $(sysctl -n vm.loadavg 2>/dev/null)"
  echo "git branch: $(git rev-parse --abbrev-ref HEAD)"; echo "git HEAD: $(git rev-parse HEAD)  (tracked files modified: $dirty)"
  echo "stock adb: $($STOCK version | head -1)"
  echo "sha256 stock adb: $(shasum -a 256 "$(command -v "$STOCK")" | cut -d' ' -f1)"
  echo "sha256 $ADB2_BIN: $(shasum -a 256 "$ADB2_BIN" | cut -d' ' -f1)"
  for f in "$ADB2_AGENT_DIR"/adb2-agent-*; do echo "sha256 agent $(basename "$f"): $(shasum -a 256 "$f" | cut -d' ' -f1)"; done
} > "$OUT/env.txt"
[ "$dirty" != 0 ] && echo "WARNING: $dirty tracked files modified (recorded in env.txt)" >&2

DRV="python3 -I bench/agent-loop/agent_loop.py"
VARIANTS=stock,cli,serve,warm
# 1. verification before timing: one round per flow, all variants, every step checked
for flow in settings trial; do
  $DRV run "$OUT/verify" $flow 1 $VARIANTS --verify-only || { echo "VERIFICATION FAILED ($flow)" >&2; exit 4; }
done
[ -n "${BENCH_VERIFY_ONLY:-}" ] && { echo "verify only: $OUT"; exit 0; }
# 2. timed, interleaved rounds (variant order rotates each round; round 0 is an untimed warm-up)
$DRV run "$OUT" settings "${SETTINGS_REPEATS:-12}" $VARIANTS || exit 5
$DRV run "$OUT" trial "${TRIAL_REPEATS:-8}" $VARIANTS || exit 5
# loadavg at the end, for the record
echo "loadavg(at end): $(sysctl -n vm.loadavg 2>/dev/null)" >> "$OUT/env.txt"
python3 -I bench/agent-loop/summarize.py "$OUT" > "$OUT/tables.md"; src=$?
cat "$OUT/tables.md"
# a physical device's verify dir and logs must not carry its serial
[ $PHYSICAL = 1 ] && grep -rl "$S" "$OUT" 2>/dev/null && { echo "serial found in result dir: scrub before committing" >&2; exit 6; }
echo "$OUT"
exit $src
