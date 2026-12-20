#!/usr/bin/env bash
# M1 + M2 kill tests (docs/PLAN.md section 8) against one device, end to end through
# `adb2 serve --stdio`, with same-session stock comparators (A, B, C: see spike_stock.py) taken
# before and after, and a drift gate. Generates every file in the result dir.
#   PORT=<private adb server port> SERIAL=<serial> LABEL=<name> TRANSPORT="emulator TCP|USB 2" \
#   AGENT_DIR=<dir with adb2-agent-<triple>> bench/probes/spike_m1m2.sh
# Needs: cargo build --release -p adb2-cli --bins --examples, and the agent built for the device ABI.
# Refuses to time while rustc or hyperfine runs or while host load1 >= LOAD_MAX (default 4, waits
# up to 20 min), and refuses a dirty git tree (ALLOW_DIRTY=1 to override; recorded in env.txt).
# Output: bench/results/spike-m1m2/<LABEL>-<ts>/ ; exit 4 when a stock drift gate fails.
set -euo pipefail
: "${PORT:?}" "${SERIAL:?}" "${LABEL:?}" "${TRANSPORT:?}" "${AGENT_DIR:?}"
cd "$(dirname "$0")/../.."
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=$PORT ANDROID_SERIAL=$SERIAL ADB2_AGENT_DIR=$AGENT_DIR
ADB2=target/release/adb2; E2E=target/release/examples/spike_e2e
LOAD_MAX=${LOAD_MAX:-4}
dirty=$(git status --porcelain | { grep -v '^?? bench/results/' || true; } | wc -l | tr -d ' ')
if [ "$dirty" != 0 ] && [ -z "${ALLOW_DIRTY:-}" ]; then echo "dirty tree ($dirty files): commit first" >&2; exit 3; fi

# WAIT_HYPERFINE=0: an emulator run on a private server need not wait for another session's
# hyperfine on the USB phone (the load gate still applies); phone runs must wait.
busy() { pgrep -x rustc >/dev/null || { [ "${WAIT_HYPERFINE:-1}" = 1 ] && pgrep -f 'hyperfin[e]' >/dev/null; }; }
load1() { sysctl -n vm.loadavg 2>/dev/null | awk '{print $2}' || awk '{print $1}' /proc/loadavg; }
for i in $(seq 1 240); do
  if busy || awk "BEGIN{exit !($(load1) >= $LOAD_MAX)}"; then sleep 5; else break; fi
done
if busy || awk "BEGIN{exit !($(load1) >= $LOAD_MAX)}"; then echo "host busy (rustc/hyperfine/load1 $(load1)): refusing to time" >&2; exit 3; fi

OUT=bench/results/spike-m1m2/$LABEL-$(date +%Y%m%d-%H%M%S); mkdir -p "$OUT/m"
# Privacy: property VALUES of a physical device (carrier, country, serial numbers, ...) must never
# land in the committed result dir. Only a device that says it is an emulator keeps its values
# (fail closed: anything else, or a failed query, is physical). Physical runs keep value files in a
# scratch dir that is removed at exit; only sha256 / line counts / diff counts stay.
qemu=$(adb shell 'getprop ro.kernel.qemu; getprop ro.boot.qemu' </dev/null 2>/dev/null | tr -d '\r' | grep -c '^1$' || true)
if [ "${qemu:-0}" -ge 1 ]; then VALDIR=$OUT; PHYSICAL=0
else VALDIR=$(mktemp -d); PHYSICAL=1; trap 'rm -rf "$VALDIR"' EXIT; fi
export VALUES_DIR=$VALDIR
if [ "$PHYSICAL" = 1 ]; then export ADB2_E2E_NO_SAMPLES=1; fi
{
  echo "date: $(date -u +%FT%TZ)"
  echo "session: ${CLAUDE_SESSION:-01Fmt95Bv4SPvXtVJ9DCuSef}"
  echo "transport: $TRANSPORT"
  if [ "$PHYSICAL" = 1 ]; then echo "serial: <redacted>  server_port: $PORT"; else echo "serial: $SERIAL  server_port: $PORT"; fi
  echo "boot_id(host): $(sysctl -n kern.bootsessionuuid 2>/dev/null || cat /proc/sys/kernel/random/boot_id)"
  echo "loadavg(host, at start): $(sysctl -n vm.loadavg 2>/dev/null)"
  if [ "$PHYSICAL" = 1 ]; then echo "device: physical / $(adb shell getprop ro.product.cpu.abi)"
  else echo "device: $(adb shell getprop ro.product.model) / android $(adb shell getprop ro.build.version.release) / $(adb shell getprop ro.product.cpu.abi)"; fi
  echo "device uptime: $(adb shell cat /proc/uptime)"
  echo "git branch: $(git rev-parse --abbrev-ref HEAD)"
  echo "git HEAD: $(git rev-parse HEAD)  (tracked files modified: $dirty)"
  echo "stock adb: $(adb version | head -1)"
  for f in "$ADB2" "$E2E" "$AGENT_DIR"/adb2-agent-*; do echo "sha256 $f: $(shasum -a 256 "$f" | cut -d' ' -f1)"; done
} > "$OUT/env.txt"

# every property name the device has (dump lines are `[name]: [value]`; continuation lines of
# multi-line values do not match)
adb shell getprop </dev/null | sed -n 's/^\[\([^]]*\)\]: \[.*$/\1/p' | sort -u > "$OUT/names.txt"
echo "device has $(wc -l < "$OUT/names.txt") property names" | tee "$OUT/log.txt"

# exactly 1000 names, cycled when the device has fewer (the emulator has ~545): adb2 and stock B
# are asked for the same 1000 lookups
python3 -I -c "
import sys
n = open(sys.argv[1]).read().split()
print('\n'.join((n * (1000 // len(n) + 1))[:1000]))" "$OUT/names.txt" > "$OUT/names1000.txt"
python3 -I bench/probes/spike_stock.py "$OUT/names1000.txt" "$OUT" before | tee -a "$OUT/log.txt"

# correctness: the 1000 values the agent returns through serve, concatenated, equal stock's shell loop output
"$E2E" "$ADB2" dump "$OUT/names1000.txt" "$VALDIR/values_adb2.out"
python3 -I bench/probes/spike_stock.py "$OUT/names1000.txt" "$OUT" verify

"$E2E" "$ADB2" "$OUT/m" "$OUT/names1000.txt" | tee -a "$OUT/log.txt"
python3 -I bench/probes/spike_stock.py "$OUT/names1000.txt" "$OUT" after | tee -a "$OUT/log.txt"
# Correctness verdict (needs B_before, B_verify and B_after, so it runs here). A value may
# legitimately change between reads (cache_key.* counters, telephony state): such lines are the
# ones where stock's own reads differ, and are counted.
vrc=0
python3 -I - "$OUT" "$VALDIR" <<'PY' | tee -a "$OUT/log.txt" || vrc=1
import sys
d, v = sys.argv[1], sys.argv[2]
rd = lambda f: open(f"{v}/{f}", "rb").read().split(b"\n")
a, b, c, e = rd("values_adb2.out"), rd("B_before.out"), rd("B_verify.out"), rd("B_after.out")
assert len(a) == len(b) == len(c) == len(e), (len(a), len(b), len(c), len(e))
names = open(f"{d}/names1000.txt").read().split()
# a line where stock's own three reads (before, right after adb2's read, end of run) differ is
# volatile (cache_key.* counters, telephony state): it cannot be compared. Every other line must be
# equal to adb2's.
moved = [i for i in range(len(a)) if not (b[i] == c[i] == e[i])]
bad = [i for i in range(len(a)) if i not in moved and a[i] != b[i]]
print(f"verify: {len(names)} property values, adb2 (via agent) vs stock loop before, right after and at the end: "
      f"{len(a) - len(bad) - len(moved)} lines compared equal to stock, {len(bad)} unexplained differences, {len(moved)} volatile lines (stock itself changed between its three reads)")
open(f"{v}/verify_moved.txt", "w").write("".join(f"line {i + 1}\n" for i in moved))
if bad:
    print("VERIFY FAILED at lines", [i + 1 for i in bad][:20])
    sys.exit(1)
PY
if [ "$PHYSICAL" = 1 ]; then
  { echo "Property values of this physical device are not published (privacy). Hashes and line counts of what the run produced:";
    for f in "$VALDIR"/*.out "$VALDIR"/verify_moved.txt; do echo "$(basename "$f") sha256=$(shasum -a 256 "$f" | cut -d' ' -f1) lines=$(wc -l < "$f" | tr -d ' ')"; done; } > "$OUT/VALUES-REDACTED.txt"
fi
rc=$vrc; python3 -I bench/probes/spike_summary.py "$OUT" > "$OUT/SUMMARY.md" || rc=$?
# the serial is as private as the values on a physical device
if [ "$PHYSICAL" = 1 ]; then
  for f in "$OUT"/env.txt "$OUT"/log.txt "$OUT"/SUMMARY.md; do sed -i.bak "s/$SERIAL/<serial redacted>/g" "$f"; rm -f "$f.bak"; done
fi
cat "$OUT/SUMMARY.md"
echo "$OUT"
exit $rc
