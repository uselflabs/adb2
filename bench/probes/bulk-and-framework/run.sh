#!/usr/bin/env bash
# Runs the bulk-and-framework probes against stock adb in one session and saves
# everything under bench/results/bulk-and-framework/<ts>/.
# Env: SERIAL (required), ANDROID_ADB_SERVER_PORT (required, private 5130-5199),
#      ROUNDS (default 20), BIG_ROUNDS (default 3), WHICH (framework,small,skip,big,ratios)
set -euo pipefail
: "${SERIAL:?}" "${ANDROID_ADB_SERVER_PORT:?}"
[ "$ANDROID_ADB_SERVER_PORT" != 5037 ] || { echo "refusing port 5037" >&2; exit 2; }
ROOT=$(cd "$(dirname "$0")/../../.." && pwd); P="$ROOT/bench/probes/bulk-and-framework"
FIX="$ROOT/bench/fixtures/bulk-and-framework"; mkdir -p "$FIX"
TS=$(date +%Y%m%d-%H%M%S); OUT="$ROOT/bench/results/bulk-and-framework/$TS"; mkdir -p "$OUT"
WHICH=${WHICH:-framework,small,skip,stream,big,ratios}
transport=$([[ $SERIAL == emulator-* ]] && echo emulator-tcp || echo usb-phone)
{
  echo "date=$(date -u +%FT%TZ)"; echo "transport=$transport"
  echo "host=$(uname -sm) $(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)"
  echo "adb=$(adb version | head -2 | tr '\n' ' ')"
  echo "android_release=$(adb -s "$SERIAL" shell getprop ro.build.version.release | tr -d '\r')"
  echo "sdk=$(adb -s "$SERIAL" shell getprop ro.build.version.sdk | tr -d '\r')"
  echo "rounds=${ROUNDS:-20} big_rounds=${BIG_ROUNDS:-3} which=$WHICH"
  echo "rustc_running=$(pgrep -x rustc | wc -l | tr -d ' ')"
  echo "loadavg_start=$(sysctl -n vm.loadavg)"
} > "$OUT/env.txt"
# Fixtures: random (incompressible), a real APK prefix (the largest APK on the image),
# the image's own text config files, and one screenshot PNG.
[ -f "$FIX/rand100.bin" ] || head -c 104857600 /dev/urandom > "$FIX/rand100.bin"
if [ ! -f "$FIX/apk100.bin" ]; then
  apk=$(adb -s "$SERIAL" shell 'ls -S /product/app/*/*.apk /system/app/*/*.apk 2>/dev/null | head -1' | tr -d '\r')
  adb -s "$SERIAL" exec-out cat "$apk" | head -c 104857600 > "$FIX/apk100.bin"; echo "apk_fixture=$apk" >> "$OUT/env.txt"
fi
[ -f "$FIX/text.bin" ] || adb -s "$SERIAL" exec-out 'find /system/etc /product/etc /vendor/etc -type f \( -name "*.xml" -o -name "*.json" -o -name "*.conf" -o -name "*.txt" -o -name "*.rc" -o -name "*.cfg" \) 2>/dev/null | sort | xargs cat 2>/dev/null' > "$FIX/text.bin"
[ -f "$FIX/screen.png.bin" ] || adb -s "$SERIAL" exec-out screencap -p > "$FIX/screen.png.bin"
# Device evidence: on this image the framework CLIs are sh wrappers around `cmd` (no app_process).
for c in pm am settings input wm; do echo "== /system/bin/$c"; adb -s "$SERIAL" shell cat /system/bin/$c; done > "$OUT/device-wrappers.txt"
[[ $WHICH == *ratios* ]] && "$P/compress_ratio.sh" "$FIX" > "$OUT/compress-ratios.md" || true
[[ $WHICH == *framework* ]] && python3 -I -u "$P/framework_probe.py" "$SERIAL" "$ANDROID_ADB_SERVER_PORT" "${ROUNDS:-20}" "$OUT" | tee "$OUT/framework.md"
echo "loadavg_after_framework=$(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
B=$(echo "$WHICH" | tr ',' '\n' | grep -E "^(small|skip|stream)$" | paste -sd, - || true)
[ -n "$B" ] && python3 -I -u "$P/bulk_probe.py" "$SERIAL" "$ANDROID_ADB_SERVER_PORT" "${ROUNDS:-20}" "$FIX" "$OUT/small" "$B" | tee "$OUT/small.txt"
echo "loadavg_after_small=$(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
[[ $WHICH == *big* ]] && python3 -I -u "$P/bulk_probe.py" "$SERIAL" "$ANDROID_ADB_SERVER_PORT" "${BIG_ROUNDS:-3}" "$FIX" "$OUT/big" big | tee "$OUT/big.txt"
echo "loadavg_end=$(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
echo "$OUT"
