#!/usr/bin/env bash
# #74 PR 1 probe: `adb2 screenshot` (png-fast route) against stock `exec-out screencap -p`, emulator.
#
# Env (required): ANDROID_ADB_SERVER_PORT (private, 5130-5199), SERIAL (an emulator you started).
# Optional: ADB (stock adb), ADB2 (release adb2), AGENT (aarch64 adb2-agent), ROUNDS (15), OUT.
#
# Per scene (home, settings):
#   1. exactness: stock vs stock (control, must be identical), adb2 vs stock (must be identical),
#      adb2 vs a stock PNG with one channel of one pixel changed by 1 (negative control, must differ)
#   2. interleaved A/B timing with a drift check: stock, adb2 (agent in place), stock again
# Then the cold push: the agent is deleted from the device before each of N runs.
# `cmp` does not apply to PNG bytes (stock's vary run to run): pixels are compared with pixcmp.
set -euo pipefail
: "${ANDROID_ADB_SERVER_PORT:?set a private port}"
: "${SERIAL:?set SERIAL}"
[ "$ANDROID_ADB_SERVER_PORT" != 5037 ] || { echo "refusing port 5037" >&2; exit 2; }
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
export ADB_USB=0
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
ADB=${ADB:-$HOME/Library/Android/sdk/platform-tools/adb}
ADB2=${ADB2:-$ROOT/target/release/adb2}
AGENT=${AGENT:-$ROOT/target/aarch64-linux-android/release/adb2-agent}
PIXCMP=$ROOT/bench/probes/screen-ui/rawenc/target/release/pixcmp
AB=$ROOT/bench/probes/screen-ui/ab.py
ROUNDS=${ROUNDS:-15}
OUT=${OUT:-$ROOT/bench/results/screenshot-fast/$(date +%Y%m%d-%H%M%S)}
mkdir -p "$OUT/agents"
cp "$AGENT" "$OUT/agents/adb2-agent-aarch64-linux-android"
export ADB2_AGENT_DIR=$OUT/agents
a() { "$ADB" -s "$SERIAL" "$@"; }
{
  echo "date $(date -u +%FT%TZ)"; echo "serial $SERIAL (emulator TCP, arm64)"; echo "port $ANDROID_ADB_SERVER_PORT"
  echo "adb $("$ADB" version | head -1)"; echo "adb2 sha256 $(shasum -a 256 "$ADB2" | cut -c1-16) agent $(shasum -a 256 "$AGENT" | cut -c1-16)"
  echo "git $(git -C "$ROOT" rev-parse --short HEAD) $(git -C "$ROOT" status --short | wc -l | tr -d ' ') dirty files"
  echo "load1 at start $(sysctl -n vm.loadavg)"
  a shell getprop ro.build.fingerprint
} > "$OUT/env.txt"

scene() {
  case $1 in
    home) a shell input keyevent KEYCODE_HOME ;;
    settings) a shell am start -a android.settings.SETTINGS >/dev/null ;;
  esac
  sleep 4
}

flip1() { # copy of $1 with the red channel of pixel (0,0) changed by 1
  python3 -I - "$1" "$2" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGBA")
r, g, b, al = im.getpixel((0, 0))
im.putpixel((0, 0), ((r + 1) % 256, g, b, al))
im.save(sys.argv[2])
PY
}

for S in home settings; do
  D=$OUT/$S; mkdir -p "$D"
  scene $S
  # stock, adb2, stock again: the screen may change between shots (a clock, an animation), so a
  # triple counts only when the two stock shots are identical (control valid); retry up to 10 times
  for try in 1 2 3 4 5 6 7 8 9 10; do
    a exec-out screencap -p > "$D/stock1.png"
    "$ADB2" -s "$SERIAL" screenshot -o "$D/adb2.png"
    a exec-out screencap -p > "$D/stock2.png"
    "$PIXCMP" "$D/stock1.png" "$D/stock2.png" > "$D/exact-stock-vs-stock.json" && break
    echo "$S: control invalid on try $try (stock differs from stock): $(cat "$D/exact-stock-vs-stock.json")" >> "$OUT/env.txt"
  done
  flip1 "$D/stock1.png" "$D/stock1-flipped.png"
  "$PIXCMP" "$D/adb2.png" "$D/stock1.png" > "$D/exact-adb2-vs-stock.json" || true
  "$PIXCMP" "$D/adb2.png" "$D/stock1-flipped.png" > "$D/exact-negative-control.json" || true
  echo "== $S exactness"; head -c 300 "$D"/exact-*.json
  ls -l "$D"/*.png | awk '{print $5, $9}' > "$D/sizes.txt"
  AB_MAX_LOAD=${AB_MAX_LOAD:-8} python3 -I "$AB" "$D/ab" "$ROUNDS" 2 \
    "stock=$ADB -s $SERIAL exec-out screencap -p > /dev/null" \
    "adb2=$ADB2 -s $SERIAL screenshot -o $D/t.png" \
    "stock_again=$ADB -s $SERIAL exec-out screencap -p > /dev/null" | tee "$D/ab.txt"
done

# cold push: the agent is removed before each run (its content-addressed path is a glob)
scene home
: > "$OUT/cold.tsv"
for i in 1 2 3 4 5 6 7 8 9 10; do
  a shell 'rm -f /data/local/tmp/adb2-agent-*'
  s=$(python3 -c 'import time;print(time.perf_counter())')
  "$ADB2" -s "$SERIAL" --json screenshot -o "$OUT/cold.png" > "$OUT/cold.json"
  e=$(python3 -c 'import time;print(time.perf_counter())')
  python3 -c "print(f'{($e-$s)*1000:.1f}')" >> "$OUT/cold.tsv"
  grep -q '"agent_pushed":true' "$OUT/cold.json" || echo "run $i did not push" >> "$OUT/env.txt"
done
python3 -I -c "
import statistics as s
v=[float(x) for x in open('$OUT/cold.tsv')]
print('cold push+shot ms: median %.1f min %.1f max %.1f n=%d' % (s.median(v), min(v), max(v), len(v)))" | tee "$OUT/cold-summary.txt"
echo "load1 at end $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
echo "saved in $OUT"
