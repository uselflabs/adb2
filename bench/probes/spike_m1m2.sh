#!/usr/bin/env bash
# M1 + M2 kill tests (docs/PLAN.md section 8) against one device, with a same-session stock baseline.
#   PORT=<private adb server port> SERIAL=<serial> LABEL=<name> TRANSPORT="emulator TCP|USB 2" \
#   AGENT_DIR=<dir with adb2-agent-<triple>> bench/probes/spike_m1m2.sh
# Needs: cargo build --release -p adb2-cli --examples; the agent built for the device ABI.
# Refuses to time while rustc or hyperfine runs. Output: bench/results/spike-m1m2/<LABEL>-<ts>/
set -euo pipefail
: "${PORT:?}" "${SERIAL:?}" "${LABEL:?}" "${TRANSPORT:?}" "${AGENT_DIR:?}"
cd "$(dirname "$0")/../.."
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ANDROID_ADB_SERVER_PORT=$PORT ANDROID_SERIAL=$SERIAL ADB2_AGENT_DIR=$AGENT_DIR
ADB2=target/release/adb2; M1=target/release/examples/spike_m1; M2=target/release/examples/spike_m2
OUT=bench/results/spike-m1m2/$LABEL-$(date +%Y%m%d-%H%M%S); mkdir -p "$OUT"

for i in $(seq 1 60); do
  if pgrep -x rustc >/dev/null || pgrep -f hyperfine >/dev/null; then sleep 5; else break; fi
done
if pgrep -x rustc >/dev/null || pgrep -f hyperfine >/dev/null; then echo "busy host: refusing to time" >&2; exit 3; fi

{
  echo "date: $(date -u +%FT%TZ)"
  echo "session: ${CLAUDE_SESSION:-01Fmt95Bv4SPvXtVJ9DCuSef}"
  echo "transport: $TRANSPORT"
  echo "serial: $SERIAL  server_port: $PORT"
  echo "boot_id(host): $(sysctl -n kern.bootsessionuuid 2>/dev/null || cat /proc/sys/kernel/random/boot_id)"
  echo "loadavg(host): $(sysctl -n vm.loadavg 2>/dev/null)"
  echo "device: $(adb shell getprop ro.product.model) / android $(adb shell getprop ro.build.version.release) / $(adb shell getprop ro.product.cpu.abi)"
  echo "device uptime: $(adb shell cat /proc/uptime)"
  echo "git HEAD: $(git rev-parse HEAD) (dirty: $(git status --porcelain | wc -l) files)"
  echo "stock adb: $(adb version | head -1)"
  for f in "$ADB2" "$M1" "$M2" "$AGENT_DIR"/adb2-agent-*; do echo "sha256 $f: $(shasum -a 256 "$f" | cut -d' ' -f1)"; done
} > "$OUT/env.txt"

stock() { # $1 = tag; 50 sequential stock getprop, per-call ms
  python3 -I - "$OUT/stock_getprop50_$1.ms" <<'PY'
import subprocess, sys, time
ms = []
for _ in range(50):
    t = time.perf_counter()
    subprocess.run(["adb", "shell", "getprop", "ro.product.model"], stdout=subprocess.DEVNULL, check=True)
    ms.append((time.perf_counter() - t) * 1000)
open(sys.argv[1], "w").write("".join(f"{x:.3f}\n" for x in ms))
print(f"stock 50 sequential getprop: total {sum(ms):.1f} ms, median {sorted(ms)[25]:.2f} ms")
PY
}
stock before | tee -a "$OUT/RESULT.raw.txt"

# correctness: 20 properties, agent vs stock `adb shell getprop <name>`
adb shell getprop | sed -n 's/^\[\(ro\.[^]]*\)\]: \[[^]]*\]$/\1/p' | head -20 > "$OUT/names.txt"
"$M1" "$PORT" "$SERIAL" "$AGENT_DIR" "$OUT/m1" verify "$OUT/names.txt" | grep -v '^open:' > "$OUT/verify_agent.tsv"
: > "$OUT/verify_stock.tsv"
while read -r n; do printf '%s\t%s\n' "$n" "$(adb shell getprop "$n" </dev/null | tr -d '\r')" >> "$OUT/verify_stock.tsv"; done < "$OUT/names.txt"
if cmp "$OUT/verify_agent.tsv" "$OUT/verify_stock.tsv"; then echo "verify: $(wc -l < "$OUT/names.txt") props identical (cmp)" | tee -a "$OUT/RESULT.raw.txt"; else echo "VERIFY FAILED" | tee -a "$OUT/RESULT.raw.txt"; exit 1; fi

echo "== M1 ==" | tee -a "$OUT/RESULT.raw.txt"
"$M1" "$PORT" "$SERIAL" "$AGENT_DIR" "$OUT/m1" | tee -a "$OUT/RESULT.raw.txt"
echo "== M2 ==" | tee -a "$OUT/RESULT.raw.txt"
"$M2" "$ADB2" "$OUT/m2" 1000 | tee -a "$OUT/RESULT.raw.txt"
stock after | tee -a "$OUT/RESULT.raw.txt"
echo "$OUT"
