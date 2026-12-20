#!/usr/bin/env bash
# screen-ui probe: screenshot and UI-dump candidates vs stock, emulator only.
#
# Env (required): ANDROID_ADB_SERVER_PORT (private, 5130-5199), SERIAL (an emulator you started).
# Optional: SCENE (settings|home), ADB (stock adb path), ROUNDS_SHOT (10), ROUNDS_UI (6), WARM_N (20), OUT (results dir).
# Prereqs: java/build.sh and rawenc (cargo build --release for host and aarch64-linux-android).
#
# What it does:
#   1. health gate: no stray app_process, stock uiautomator dump works, screenshot not black
#   2. equivalence: every lossless screenshot candidate decoded and compared pixel-for-pixel with a
#      stock `screencap -p` PNG taken right next to it; helper UI dumps compared with `cmp` against stock
#   3. interleaved A/B timings (ab.py) for screenshot and UI candidates, stock first
#   4. warm resident helper timings (warm_client.py)
#   5. coexistence: stock `uiautomator dump` while the helper holds the UiAutomation slot
set -euo pipefail
: "${ANDROID_ADB_SERVER_PORT:?set a private port}"
: "${SERIAL:?set SERIAL}"
[ "$ANDROID_ADB_SERVER_PORT" != 5037 ] || { echo "refusing port 5037" >&2; exit 2; }
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
ADB=${ADB:-$HOME/Library/Android/sdk/platform-tools/adb}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
TS=$(date +%Y%m%d-%H%M%S)
OUT=${OUT:-$ROOT/bench/results/screen-ui/$TS}
ROUNDS_SHOT=${ROUNDS_SHOT:-10}
ROUNDS_UI=${ROUNDS_UI:-6}
WARM_N=${WARM_N:-20}
HOSTENC=$HERE/rawenc/target/release/rawenc
PIXCMP=$HERE/rawenc/target/release/pixcmp
DEVENC=$HERE/rawenc/target/aarch64-linux-android/release/rawenc
JAR=$HERE/java/out/adb2-ui.jar
T=/data/local/tmp
UICP="CLASSPATH=$T/adb2-ui.jar:/system/framework/uiautomator.jar"
mkdir -p "$OUT/files"
a() { "$ADB" -s "$SERIAL" "$@"; }
waitload() { # adb-bench: time only when load1 < 5 (bounded wait, logged)
  local i=0
  while awk "BEGIN{exit !($(sysctl -n vm.loadavg | awk '{print $2}')>=5)}" && [ $i -lt 120 ]; do sleep 5; i=$((i+1)); done
  echo "load1 before $1: $(sysctl -n vm.loadavg | awk '{print $2}')" >> "$OUT/env.txt"
}

# --- env.txt (no serials or phone properties) ---
{
  echo "date: $(date -u +%FT%TZ)"
  echo "host: $(sysctl -n machdep.cpu.brand_string) ncpu=$(sysctl -n hw.ncpu)"
  echo "loadavg_start: $(sysctl -n vm.loadavg)"
  echo "rustc_running: $(pgrep -x rustc | wc -l | tr -d ' ')"
  echo "stock_adb: $("$ADB" version | head -2 | tr '\n' ' ')"
  echo "transport: emulator TCP (AVD Pixel_10_b, swiftshader_indirect, -read-only)"
  echo "device_sdk: $(a shell getprop ro.build.version.sdk | tr -d '\r')"
  echo "device_screen: $(a shell wm size | tr -d '\r')"
  echo "rounds_shot=$ROUNDS_SHOT rounds_ui=$ROUNDS_UI warm_n=$WARM_N"
} > "$OUT/env.txt"
L1=$(sysctl -n vm.loadavg | awk '{print $2}')
if awk "BEGIN{exit !($L1>=5)}"; then
  echo "NOTE: load1=$L1 >= 5 at start: out of the adb-bench load rule. Use ratios from interleaved rounds only." \
    | tee -a "$OUT/env.txt"
fi

# --- deploy ---
a push "$JAR" $T/adb2-ui.jar >/dev/null
a push "$DEVENC" $T/rawenc >/dev/null
a shell "chmod 755 $T/rawenc"

# Freeze the status bar (SystemUI demo mode) so adjacent captures can be compared pixel for pixel.
a shell 'settings put global sysui_demo_allowed 1;
  am broadcast -a com.android.systemui.demo -e command enter >/dev/null;
  am broadcast -a com.android.systemui.demo -e command clock -e hhmm 1200 >/dev/null;
  am broadcast -a com.android.systemui.demo -e command battery -e level 100 -e plugged false >/dev/null;
  am broadcast -a com.android.systemui.demo -e command network -e wifi show -e level 4 >/dev/null;
  am broadcast -a com.android.systemui.demo -e command notifications -e visible false >/dev/null'
SCENE=${SCENE:-settings}  # settings (mostly flat UI) | home (launcher over a photo wallpaper: PNG-heavy)
case $SCENE in
  settings) a shell 'am start -W -n com.android.settings/.Settings >/dev/null 2>&1; sleep 3' ;;
  home) a shell 'input keyevent KEYCODE_HOME; sleep 3' ;;
  *) echo "unknown SCENE $SCENE" >&2; exit 2 ;;
esac
echo "scene: $SCENE" >> "$OUT/env.txt"
# Settle: wait until two raw captures 1 s apart are identical (launcher animations), max 30 s.
for i in $(seq 1 30); do
  a exec-out screencap > "$OUT/settle1.raw"; sleep 1; a exec-out screencap > "$OUT/settle2.raw"
  if cmp -s "$OUT/settle1.raw" "$OUT/settle2.raw"; then echo "settled after $i tries" >> "$OUT/env.txt"; break; fi
done
rm -f "$OUT/settle1.raw" "$OUT/settle2.raw"

# --- 1. health gate ---
[ "$(a shell 'ps -A | grep -c app_process' | tr -d '\r')" = 0 ] || { echo "stray app_process on device" >&2; exit 3; }
a shell "uiautomator dump $T/gate.xml >/dev/null && grep -q '<hierarchy' $T/gate.xml" \
  || { echo "health gate: stock uiautomator dump failed" >&2; exit 3; }
a exec-out screencap -p > "$OUT/files/gate.png"
GATE_BYTES=$(wc -c < "$OUT/files/gate.png" | tr -d ' ')
[ "$GATE_BYTES" -gt 100000 ] || { echo "health gate: screenshot looks black ($GATE_BYTES bytes)" >&2; exit 3; }
echo "health gate ok (png $GATE_BYTES bytes)" | tee -a "$OUT/env.txt"

# --- 2a. screenshot equivalence ---
F=$OUT/files
eqshot() { # name, command producing $F/<name>.<ext>, file
  local name=$1 file=$3
  a exec-out screencap -p > "$F/ref-$name.png"
  bash -c "$2"
  printf '%s\t%s\t%s\n' "$name" "$(wc -c < "$file" | tr -d ' ')" "$("$PIXCMP" "$F/ref-$name.png" "$file" || true)" >> "$OUT/equivalence-shot.tsv"
}
printf 'candidate\tbytes\tpixcmp_vs_adjacent_stock_png\n' > "$OUT/equivalence-shot.tsv"
eqshot raw          "\"$ADB\" -s $SERIAL exec-out screencap > $F/raw.raw" "$F/raw.raw"
eqshot raw_hostpng  "\"$ADB\" -s $SERIAL exec-out screencap | $HOSTENC png-fast 2>/dev/null > $F/raw_hostpng.png" "$F/raw_hostpng.png"
eqshot dev_pngfast  "\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc png-fast 2>/dev/null' > $F/dev_pngfast.png" "$F/dev_pngfast.png"
eqshot dev_lz4      "\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc lz4 2>/dev/null' > $F/dev_lz4.lz4" "$F/dev_lz4.lz4"
eqshot dev_zstd1    "\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc zstd1 2>/dev/null' > $F/dev_zstd1.zst" "$F/dev_zstd1.zst"
a exec-out screencap -j > "$F/stock_j.jpg"
printf 'stock_j\t%s\tlossy JPEG (quality 100, screencap.cpp); not pixel-compared\n' "$(wc -c < "$F/stock_j.jpg" | tr -d ' ')" >> "$OUT/equivalence-shot.tsv"
cat "$OUT/equivalence-shot.tsv"

waitload device-stages
# device-side stage timings (capture vs encode), same raw frame fed to every codec
a shell "screencap > $T/frame.raw"
{
  for c in raw png-fast png-default lz4 zstd1 zstd3; do
    a shell "$T/rawenc $c < $T/frame.raw 2>&1 >/dev/null"
    a shell "$T/rawenc $c --half < $T/frame.raw 2>&1 >/dev/null" | sed 's/^/half /'
  done
  echo "--- device wall/cpu (toybox time) ---"
  for c in "screencap -p" "screencap" "screencap -j" "screencap | $T/rawenc png-fast" "screencap | $T/rawenc lz4" "screencap | $T/rawenc zstd1"; do
    echo "## $c"; a shell "time sh -c '$c > /dev/null 2>&1'" 2>&1
  done
} > "$OUT/device-stages.txt" 2>&1
cat "$OUT/device-stages.txt"

# codec losslessness on ONE frozen frame (independent of screen changes): device codec(frame.raw) decoded == frame.raw
a exec-out "cat $T/frame.raw" > "$F/frame.raw"
{
  printf 'codec\tbytes\tpixcmp_vs_same_raw_frame\n'
  for c in png-fast lz4 zstd1; do
    ext=png; [ $c = lz4 ] && ext=lz4; [ $c = zstd1 ] && ext=zst
    a exec-out "$T/rawenc $c < $T/frame.raw 2>/dev/null" > "$F/codec.$ext"
    printf '%s\t%s\t%s\n' "$c" "$(wc -c < "$F/codec.$ext" | tr -d ' ')" "$("$PIXCMP" "$F/frame.raw" "$F/codec.$ext" || true)"
  done
  "$HOSTENC" png-fast --in lz4 < "$F/codec.lz4" 2>/dev/null > "$F/codec-lz4-host.png"
  printf 'lz4->host png-fast\t%s\t%s\n' "$(wc -c < "$F/codec-lz4-host.png" | tr -d ' ')" "$("$PIXCMP" "$F/frame.raw" "$F/codec-lz4-host.png" || true)"
} > "$OUT/equivalence-codec.tsv"
cat "$OUT/equivalence-codec.tsv"
rm -f "$F"/codec.* "$F/codec-lz4-host.png"

# --- 2b. UI dump equivalence ---
a shell "uiautomator dump $T/stock.xml >/dev/null; cat $T/stock.xml" > "$F/ui-stock.xml"
a exec-out "$UICP app_process /system/bin Adb2Ui dump 1000 2>/dev/null" > "$F/ui-cold1000.framed"
python3 -I "$HERE/warm_client.py" "$ADB" "$SERIAL" "$F" "dump 0" 1 "dump 1000" 1 > /dev/null
a shell "uiautomator dump $T/stock2.xml >/dev/null; cat $T/stock2.xml" > "$F/ui-stock2.xml"
tail -n +2 "$F/ui-cold1000.framed" > "$F/ui-cold1000.xml"
{
  printf 'pair\tresult\n'
  for x in ui-cold1000.xml warm-dump-0.bin warm-dump-1000.bin ui-stock2.xml; do
    if cmp -s "$F/ui-stock.xml" "$F/$x"; then r=identical; else r="DIFF ($(cmp "$F/ui-stock.xml" "$F/$x" 2>&1 | head -1))"; fi
    printf 'stock vs %s\t%s\n' "$x" "$r"
  done
} > "$OUT/equivalence-ui.tsv"
cat "$OUT/equivalence-ui.tsv"

# --- 3. interleaved timings ---
echo "== screenshot A/B (emulator TCP) =="
python3 -I "$HERE/ab.py" "$OUT/ab-shot" "$ROUNDS_SHOT" 1 \
  "stock_png=\"$ADB\" -s $SERIAL exec-out screencap -p > $F/t.png" \
  "stock_raw=\"$ADB\" -s $SERIAL exec-out screencap > $F/t.raw" \
  "stock_png_again=\"$ADB\" -s $SERIAL exec-out screencap -p > $F/t8.png" \
  "raw_hostpng=\"$ADB\" -s $SERIAL exec-out screencap | $HOSTENC png-fast 2>/dev/null > $F/t2.png" \
  "dev_pngfast=\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc png-fast 2>/dev/null' > $F/t3.png" \
  "dev_lz4_hostpng=\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc lz4 2>/dev/null' | $HOSTENC png-fast --in lz4 2>/dev/null > $F/t4.png" \
  "dev_zstd1=\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc zstd1 2>/dev/null' > $F/t5.zst" \
  "stock_jpeg_j=\"$ADB\" -s $SERIAL exec-out screencap -j > $F/t6.jpg" \
  "dev_half_pngfast=\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc png-fast --half 2>/dev/null' > $F/t7.png" \
  | tee "$OUT/ab-shot.txt"

echo "== UI dump A/B (emulator TCP) =="
python3 -I "$HERE/ab.py" "$OUT/ab-ui" "$ROUNDS_UI" 1 \
  "stock_dump=\"$ADB\" -s $SERIAL exec-out uiautomator dump /dev/tty > $F/u1.xml" \
  "stock_dump_compressed=\"$ADB\" -s $SERIAL exec-out uiautomator dump --compressed /dev/tty > $F/u2.xml" \
  "cold_helper_idle1000=\"$ADB\" -s $SERIAL exec-out '$UICP app_process /system/bin Adb2Ui dump 1000 2>/dev/null' > $F/u3.xml" \
  "cold_helper_idle0=\"$ADB\" -s $SERIAL exec-out '$UICP app_process /system/bin Adb2Ui dump 0 2>/dev/null' > $F/u4.xml" \
  "dumpsys_activity_top=\"$ADB\" -s $SERIAL exec-out dumpsys activity top > $F/u5.txt" \
  "dumpsys_window_focus=\"$ADB\" -s $SERIAL exec-out 'dumpsys window displays | grep -E mCurrentFocus\|mFocusedApp' > $F/u6.txt" \
  | tee "$OUT/ab-ui.txt"

waitload warm
# --- 4. warm resident helper (one process, many requests) ---
echo "== warm helper =="
python3 -I "$HERE/warm_client.py" "$ADB" "$SERIAL" "$OUT/warm" \
  "dump 0" "$WARM_N" "dump 100" "$WARM_N" "dump 1000" 5 \
  "shot raw" "$WARM_N" "shot png" 5 "shot pngfast" "$WARM_N" "shot jpeg80" "$WARM_N" "shot webpll" 3 | tee "$OUT/warm.txt"
a exec-out screencap -p > "$F/ref-warm.png"
for x in pngfast png; do
  printf 'warm_%s\t%s\t%s\n' "$x" "$(wc -c < "$OUT/warm/warm-shot-$x.bin" | tr -d ' ')" \
    "$("$PIXCMP" "$F/ref-warm.png" "$OUT/warm/warm-shot-$x.bin" || true)" >> "$OUT/equivalence-shot.tsv"
done
tail -2 "$OUT/equivalence-shot.tsv"
rm -f "$OUT"/warm/*.bin

# --- 5. coexistence with stock uiautomator ---
python3 -I "$HERE/coexist.py" "$ADB" "$SERIAL" | tee "$OUT/coexist.txt" || true

echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
a shell 'am broadcast -a com.android.systemui.demo -e command exit >/dev/null' || true
# keep only small evidence files
find "$F" -type f \( -name 't*' -o -name 'u[0-9]*' -o -name '*.raw' -o -name '*.lz4' -o -name '*.zst' -o -name '*.framed' \) -delete
a shell "rm -f $T/frame.raw $T/gate.xml $T/stock.xml $T/stock2.xml $T/x.xml $T/adb2-ui-dump.xml $T/adb2-ui.err"
echo "results: $OUT"
