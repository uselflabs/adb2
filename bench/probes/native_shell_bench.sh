#!/usr/bin/env bash
# Same-session timing of native `adb2 shell` against stock adb (hyperfine -N, release build), with a
# second stock run for the drift check and the in-process cost of the shell_v2 feature gate.
#   ADB_BENCH_SERIAL=emulator-5572 ADB_BENCH_PORT=5144 [ADB_BIN=target/release/adb2] bench/probes/native_shell_bench.sh
# Result: bench/results/adb2-native-shell/<ts>/{stock-a,adb2,stock-b}/*.json (names match bench/run.sh, so
# bench/compare.py works), env.txt, features.txt. Aborts while rustc runs. Private port only.
set -uo pipefail
: "${ADB_BENCH_SERIAL:?}"; PORT="${ADB_BENCH_PORT:?}"
[ "$PORT" -ge 5130 ] && [ "$PORT" -le 5199 ] || { echo "port must be 5130-5199" >&2; exit 2; }
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_VIA_LOG
export ANDROID_ADB_SERVER_PORT=$PORT
cd "$(cd "$(dirname "$0")/../.." && pwd)"
pgrep -x rustc >/dev/null && { echo "rustc is running: timings would be polluted" >&2; exit 3; }
S=$ADB_BENCH_SERIAL; BIN=${ADB_BIN:-target/release/adb2}
OUT=bench/results/adb2-native-shell/$(date +%Y%m%d-%H%M%S); mkdir -p "$OUT"/{stock-a,adb2,stock-b}
{ echo "date: $(date -u +%FT%TZ)"; echo "git: $(git rev-parse HEAD)"; echo "serial: $S (emulator TCP) port: $PORT"
  adb version | head -2; echo "android: $(adb -s $S shell getprop ro.build.version.release)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"; echo "uptime: $(adb -s $S shell cat /proc/uptime | cut -d' ' -f1)s"; } > "$OUT/env.txt"
# verification: native really served it, and output equals stock
L=$(mktemp); [ "$(ADB2_VIA_LOG=$L "$BIN" -s $S shell getprop ro.product.model)" = "$(adb -s $S shell getprop ro.product.model)" ] && [ "$(cat $L)" = native ] || { echo "verification failed (not native or output differs)" >&2; exit 4; }; rm -f "$L"
run() { # dir bin
  for w in "d_shell_true:true" "d_getprop:getprop ro.product.model"; do
    hyperfine -N -w 5 -r 100 --export-json "$OUT/$1/${w%%:*}.json" "$2 -s $S shell ${w#*:}" >> "$OUT/hyperfine.log" 2>&1 || echo "hyperfine failed $1 ${w%%:*}" >> "$OUT/FAILED"
  done
}
run stock-a adb; run adb2 "$BIN"; run stock-b adb
cargo run -q --release -p adb2-core --example shell_probe -- 127.0.0.1:$PORT $S 400 > "$OUT/features.txt" 2>&1
echo "## stock-a vs stock-b (drift)"; python3 -I bench/compare.py "$OUT/stock-a" "$OUT/stock-b" --max-drift 15
echo; echo "## stock-a vs adb2"; python3 -I bench/compare.py "$OUT/stock-a" "$OUT/adb2"
echo; cat "$OUT/features.txt"; echo "results: $OUT"
