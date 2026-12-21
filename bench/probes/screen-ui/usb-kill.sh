#!/usr/bin/env bash
# Issue #74 step 0: screenshot kill test on a USB phone (read-only on the device).
# Unlike run.sh this never changes a device setting (no SystemUI demo mode): the status-bar clock is
# handled by settling on identical raw frames and by comparing a frozen frame (see exactness below).
#
# Env (required): ANDROID_ADB_SERVER_PORT (the server that owns the phone), SERIAL.
# Optional: SCENE (home|settings; settings returns HOME at exit), ADB, ROUNDS (12), DEV_N (10, on-device repetitions), OUT.
# Prereq: rawenc built for host (pixcmp) and for aarch64-linux-android; zstd-sys needs the NDK clang too:
#   N=<ndk>/toolchains/llvm/prebuilt/darwin-x86_64/bin CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$N/aarch64-linux-android30-clang \
#   CC_aarch64_linux_android=$N/aarch64-linux-android30-clang AR_aarch64_linux_android=$N/llvm-ar \
#   cargo build --release --target aarch64-linux-android --bin rawenc
# Why not run.sh: it turns on SystemUI demo mode (`settings put`), which a borrowed phone must not get.
# Results hold no serial and no screenshots (a personal phone's screen): only sizes, sha256 and pixcmp JSON.
set -euo pipefail
: "${ANDROID_ADB_SERVER_PORT:?}"; : "${SERIAL:?}"
[ "$ANDROID_ADB_SERVER_PORT" != 5037 ] || { echo "refusing port 5037" >&2; exit 2; }
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL
ADB=${ADB:-$HOME/Library/Android/sdk/platform-tools/adb}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
OUT=${OUT:-$ROOT/bench/results/screen-ui/$(date +%Y%m%d-%H%M%S)-a04-${SCENE:-home}}
ROUNDS=${ROUNDS:-12}; DEV_N=${DEV_N:-10}
PIXCMP=$HERE/rawenc/target/release/pixcmp
DEVENC=$HERE/rawenc/target/aarch64-linux-android/release/rawenc
T=/data/local/tmp
F=$OUT/files; mkdir -p "$F"
a() { "$ADB" -s "$SERIAL" "$@"; }
cleanup() { [ "${SCENE:-home}" = home ] || a shell input keyevent KEYCODE_HOME || true; a shell "rm -f $T/rawenc $T/frame.raw; ls $T/rawenc $T/frame.raw 2>&1" > "$OUT/cleanup.txt" 2>&1 || true; }
trap cleanup EXIT

{
  echo "date: $(date -u +%FT%TZ)"
  echo "host: $(sysctl -n machdep.cpu.brand_string) ncpu=$(sysctl -n hw.ncpu)"
  echo "loadavg_start: $(sysctl -n vm.loadavg)"
  echo "stock_adb: $("$ADB" version | head -2 | tr '\n' ' ')"
  echo "transport: USB 2.0 high speed (480 Mb/s link, system_profiler), Samsung A04 SM-A045F"
  echo "device_sdk: $(a shell getprop ro.build.version.sdk | tr -d '\r') abi: $(a shell getprop ro.product.cpu.abilist | tr -d '\r')"
  echo "device_screen: $(a shell wm size | tr -d '\r')"
  echo "low_power (read-only): $(a shell settings get global low_power | tr -d '\r')"
  echo "rounds=$ROUNDS dev_n=$DEV_N"
} > "$OUT/env.txt"

gate() { # the phone must be awake, unlocked and on a non-black screen, or the timings are void
  local st; st=$(a shell 'dumpsys power | grep -E "mWakefulness="; dumpsys window | grep -E "isKeyguardShowing=|mCurrentFocus="' | tr -d '\r')
  echo "gate $1: $(echo "$st" | tr -s ' \n' ' ')" >> "$OUT/env.txt"
  echo "$st" | grep -q 'mWakefulness=Awake' && echo "$st" | grep -q 'isKeyguardShowing=false' \
    || { echo "gate $1 failed: phone asleep or locked" | tee -a "$OUT/env.txt" >&2; exit 3; }
}
a push "$DEVENC" $T/rawenc >/dev/null
a shell "chmod 755 $T/rawenc"
SCENE=${SCENE:-home}
case $SCENE in
  home) a shell 'input keyevent KEYCODE_HOME; sleep 3' ;;
  settings) a shell 'am start -W -a android.settings.SETTINGS >/dev/null 2>&1; sleep 3' ;;
  *) echo "unknown SCENE $SCENE" >&2; exit 2 ;;
esac
echo "scene: $SCENE" >> "$OUT/env.txt"
for i in $(seq 1 30); do # settle: two raw frames 1 s apart identical
  a shell -T screencap > "$F/s1.raw"; sleep 1; a shell -T screencap > "$F/s2.raw"
  if cmp -s "$F/s1.raw" "$F/s2.raw"; then echo "settled after $i tries" >> "$OUT/env.txt"; break; fi
done
echo "raw header (w h fmt dataspace): $(od -An -tu4 -N16 "$F/s1.raw")" >> "$OUT/env.txt"
cp "$F/s1.raw" "$F/start.raw"; rm -f "$F/s1.raw" "$F/s2.raw"
gate start
a exec-out screencap -p > "$F/gate.png"
echo "gate png bytes: $(wc -c < "$F/gate.png" | tr -d ' ')" >> "$OUT/env.txt"

# --- 1. device-side split (toybox date, ns; output to /dev/null on the device) ---
devtime() { # label, command run on the device; median over DEV_N runs
  # mksh arithmetic is 32-bit (echo $((2147483647+1)) prints -2147483648 on this phone), so the
  # nanosecond stamps are subtracted on the host.
  a shell "for i in \$(seq 1 $DEV_N); do s=\$(date +%s%N); $2 >/dev/null 2>&1; e=\$(date +%s%N); echo \$s \$e; done" \
    | tr -d '\r' | python3 -I -c 'import sys,statistics as st
v=sorted((int(e)-int(s))/1e6 for s,e in (l.split() for l in sys.stdin if l.strip()))
print(f"{sys.argv[1]}\tn={len(v)}\tmedian_ms={st.median(v):.1f}\tmin={v[0]:.1f}\tmax={v[-1]:.1f}\tall={[round(x,1) for x in v]}")' "$1"
}
{
  printf 'load1 %s\n' "$(sysctl -n vm.loadavg | awk '{print $2}')"
  a shell "screencap > $T/frame.raw"
  for rep in 1 2; do
    devtime "screencap_raw" "screencap"
    devtime "screencap_png" "screencap -p"
    devtime "rawenc_pngfast_frozen_wall" "$T/rawenc png-fast < $T/frame.raw"
    devtime "screencap_pipe_pngfast" "screencap | $T/rawenc png-fast"
  done
  echo "--- rawenc internal timings on the frozen frame (stderr) ---"
  for i in $(seq 1 "$DEV_N"); do a shell "$T/rawenc png-fast < $T/frame.raw 2>&1 >/dev/null" | tr -d '\r'; done
  echo "--- toybox time ---"
  for c in "screencap" "screencap -p" "screencap | $T/rawenc png-fast"; do
    echo "## $c"; a shell "time sh -c '$c > /dev/null 2>&1'" 2>&1 | tr -d '\r'
  done
  printf 'load1 %s\n' "$(sysctl -n vm.loadavg | awk '{print $2}')"
} 2>&1 | tee "$OUT/device-split.txt"

# --- 2. end to end, rotated interleaved rounds (ab.py waits for load1 < AB_MAX_LOAD and logs it per run) ---
python3 -I "$HERE/ab.py" "$OUT/ab-shot" "$ROUNDS" 1 \
  "stock_png=\"$ADB\" -s $SERIAL exec-out screencap -p > $F/t1.png" \
  "shellT_pngfast=\"$ADB\" -s $SERIAL shell -T 'screencap | $T/rawenc png-fast 2>/dev/null' > $F/t2.png" \
  "execout_pngfast=\"$ADB\" -s $SERIAL exec-out 'screencap | $T/rawenc png-fast 2>/dev/null' > $F/t3.png" \
  "shellT_raw=\"$ADB\" -s $SERIAL shell -T screencap > $F/t4.raw" \
  "execout_raw=\"$ADB\" -s $SERIAL exec-out screencap > $F/t5.raw" \
  "stock_png_again=\"$ADB\" -s $SERIAL exec-out screencap -p > $F/t6.png" \
  | tee "$OUT/ab-shot.txt"
{ printf 'output bytes (last round):\n'; for x in t1.png t2.png t3.png t4.raw t5.raw t6.png; do printf '%s\t%s\n' $x "$(wc -c < "$F/$x" | tr -d ' ')"; done; } | tee -a "$OUT/ab-shot.txt"

gate after-ab

# --- 3. exactness (oracle validated first) ---
a exec-out "cat $T/frame.raw" > "$F/frame.raw"
a shell -T "$T/rawenc png-fast < $T/frame.raw 2>/dev/null" > "$F/frame-pngfast.png"
cp "$F/frame.raw" "$F/frame-flip.raw"
# negative control: flip one byte (the red channel of pixel 1000) in a decoded copy
python3 -I -c "import sys;p=sys.argv[1];b=bytearray(open(p,'rb').read());b[16+4000]^=0xFF;open(p,'wb').write(b)" "$F/frame-flip.raw"
pc() { printf '%s\t%s\n' "$1" "$("$PIXCMP" "$2" "$3" || true)"; }
{
  printf 'pair\tpixcmp\n'
  # Bracket the adjacent captures with raw frames; accept only if the screen did not change in between
  # (the status-bar clock ticks once a minute).
  for try in $(seq 1 5); do
    a shell -T screencap > "$F/adj-rawA.raw"
    a exec-out screencap -p > "$F/adj-stock1.png"
    a shell -T "screencap | $T/rawenc png-fast 2>/dev/null" > "$F/adj-pngfast.png"
    a exec-out screencap -p > "$F/adj-stock2.png"
    a shell -T screencap > "$F/adj-raw.raw"
    if cmp -s "$F/adj-rawA.raw" "$F/adj-raw.raw"; then printf 'bracket	stable on try %s (rawA == rawB)\n' "$try"; break; fi
    printf 'bracket	try %s: screen changed between rawA and rawB, retrying\n' "$try"
  done
  pc "control+ stock1 vs stock2 (adjacent)" "$F/adj-stock1.png" "$F/adj-stock2.png"
  pc "control- frame.raw vs frame-flip.raw (1 pixel flipped)" "$F/frame.raw" "$F/frame-flip.raw"
  pc "control- frame-flip.raw vs png-fast(frame.raw)" "$F/frame-flip.raw" "$F/frame-pngfast.png"
  pc "RESULT png-fast(frame.raw) vs frame.raw (frozen)" "$F/frame.raw" "$F/frame-pngfast.png"
  pc "RESULT live png-fast vs adjacent stock1" "$F/adj-stock1.png" "$F/adj-pngfast.png"
  pc "RESULT live png-fast vs adjacent stock2" "$F/adj-pngfast.png" "$F/adj-stock2.png"
  pc "raw (shell -T) vs adjacent stock2" "$F/adj-stock2.png" "$F/adj-raw.raw"
  pc "start.raw vs adj-raw.raw (minutes apart: clock/animation?)" "$F/start.raw" "$F/adj-raw.raw"
  if ! cmp -s "$F/start.raw" "$F/adj-raw.raw"; then
    W=$(od -An -tu4 -N4 "$F/start.raw" | tr -d ' ')
    cmp -l "$F/start.raw" "$F/adj-raw.raw" | awk -v w="$W" '{o=$1-17; y=int(o/(w*4)); x=int((o%(w*4))/4); if(NR==1){y0=y;y1=y;x0=x;x1=x} if(y<y0)y0=y; if(y>y1)y1=y; if(x<x0)x0=x; if(x>x1)x1=x; n++} END{printf "changed region start->end: x %d-%d, y %d-%d (%d bytes differ)\n", x0,x1,y0,y1,n}' || true
  fi
} | tee "$OUT/exactness.tsv"

echo "loadavg_end: $(sysctl -n vm.loadavg)" >> "$OUT/env.txt"
(cd "$F" && for x in t1.png t2.png t3.png t6.png gate.png adj-*.png frame-pngfast.png; do [ -f "$x" ] && printf '%s\t%s\t%s\n' "$x" "$(wc -c < "$x" | tr -d ' ')" "$(shasum -a 256 "$x" | cut -c1-16)"; done) > "$OUT/files.tsv"
rm -rf "$F"
sed -i '' "s/$SERIAL/<serial>/g" "$OUT/ab-shot/ab-summary.json"
! grep -rq "$SERIAL" "$OUT" || { echo "serial leaked into $OUT" >&2; exit 4; }
echo "results: $OUT"
