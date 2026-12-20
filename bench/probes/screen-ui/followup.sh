#!/usr/bin/env bash
# Follow-up probes (results in bench/results/screen-ui/20261221-020304-followup):
#   transitions.py; raw over exec-out vs single-write vs shell -T; shell -T screenshot pipeline on home + settings.
# Env: ANDROID_ADB_SERVER_PORT (private), SERIAL, OUT; rawenc + adb2-ui.jar already pushed by run.sh.
set -euo pipefail
: "${ANDROID_ADB_SERVER_PORT:?}" "${SERIAL:?}" "${OUT:?}"
ADB=${ADB:-$HOME/Library/Android/sdk/platform-tools/adb}
HERE=$(cd "$(dirname "$0")" && pwd); T=/data/local/tmp; S=$SERIAL; SC=$(mktemp -d)
a() { "$ADB" -s "$S" "$@"; }
mkdir -p "$OUT"
python3 -I "$HERE/transitions.py" "$ADB" "$S" "$OUT"
a shell 'input keyevent KEYCODE_HOME; sleep 3'
python3 -I "$HERE/ab.py" "$OUT/ab-raw" 8 1 \
 "stock_png=\"$ADB\" -s $S exec-out screencap -p > $SC/r1.png" \
 "stock_raw=\"$ADB\" -s $S exec-out screencap > $SC/r2.raw" \
 "raw_onewrite=\"$ADB\" -s $S exec-out 'screencap | $T/rawenc raw 2>/dev/null' > $SC/r3.raw" \
 "raw_onewrite_cat=\"$ADB\" -s $S exec-out 'screencap > $T/f.raw; cat $T/f.raw' > $SC/r4.raw" | tee "$OUT/ab-raw.txt"
python3 -I "$HERE/ab.py" "$OUT/ab-raw-service" 8 1 \
 "execout_raw=\"$ADB\" -s $S exec-out screencap > $SC/r2.raw" \
 "shellT_raw=\"$ADB\" -s $S shell -T screencap > $SC/r5.raw" \
 "execout_png=\"$ADB\" -s $S exec-out screencap -p > $SC/r1.png" \
 "shellT_png=\"$ADB\" -s $S shell -T screencap -p > $SC/r6.png" \
 "shellT_zstd1=\"$ADB\" -s $S shell -T 'screencap | $T/rawenc zstd1 2>/dev/null' > $SC/r7.zst" \
 "execout_zstd1=\"$ADB\" -s $S exec-out 'screencap | $T/rawenc zstd1 2>/dev/null' > $SC/r8.zst" | tee "$OUT/ab-raw-service.txt"
cmp "$SC/r2.raw" "$SC/r5.raw" && echo "shell -T raw bytes == exec-out raw bytes" | tee -a "$OUT/ab-raw-service.txt"
for scene in home settings; do
  if [ $scene = settings ]; then a shell 'am start -W -n com.android.settings/.Settings >/dev/null; sleep 3'; else a shell 'input keyevent KEYCODE_HOME; sleep 3'; fi
  echo "== $scene" | tee -a "$OUT/ab-shellT.txt"
  python3 -I "$HERE/ab.py" "$OUT/ab-shellT-$scene" 8 1 \
   "stock_png=\"$ADB\" -s $S exec-out screencap -p > $SC/r1.png" \
   "shellT_pngfast=\"$ADB\" -s $S shell -T 'screencap | $T/rawenc png-fast 2>/dev/null' > $SC/r9.png" \
   "shellT_zstd1=\"$ADB\" -s $S shell -T 'screencap | $T/rawenc zstd1 2>/dev/null' > $SC/r7.zst" \
   "shellT_zstd1_hostpng=\"$ADB\" -s $S shell -T 'screencap | $T/rawenc zstd1 2>/dev/null' | $HERE/rawenc/target/release/rawenc png-fast --in zstd 2>/dev/null > $SC/r10.png" | tee -a "$OUT/ab-shellT.txt"
  a exec-out screencap -p > "$SC/ref.png"
  echo "pngfast vs stock: $("$HERE/rawenc/target/release/pixcmp" "$SC/ref.png" "$SC/r9.png"); zstd->png vs stock: $("$HERE/rawenc/target/release/pixcmp" "$SC/ref.png" "$SC/r10.png")" | tee -a "$OUT/ab-shellT.txt"
done
a shell "rm -f $T/f.raw $T/tr.xml"; rm -rf "$SC"
