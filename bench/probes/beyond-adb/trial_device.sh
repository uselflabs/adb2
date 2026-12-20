# Device-side trial script: the stand-in for what `adb2 trial` runs in ONE device process.
# Usage (on device): sh trial_device.sh <pkg> <marker-regex> <timeout-s> <envjson-path>
# Prints one JSON object. Reads the battery temperature from sysfs (no dumpsys fork) when readable.
pkg="$1"; marker="$2"; to="$3"; envp="$4"
temp() { cat /sys/class/power_supply/battery/temp 2>/dev/null || dumpsys battery | sed -n 's/.*temperature: //p'; }
now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
am force-stop "$pkg"
t0=$(temp)
logcat -c
s=$(now_ms)
monkey -p "$pkg" -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1
# Block until the marker appears (no polling), bounded by timeout.
hit=$(timeout "$to" logcat -s flutter -e "$marker" -m 1 -v epoch 2>/dev/null)
d=$(now_ms)
t1=$(temp)
lines=$(logcat -d -s flutter | grep -c BENCH)
printf '{"pkg":"%s","found":%s,"detect_ms":%s,"temp_before":%s,"temp_after":%s,"bench_lines":%s}\n' \
  "$pkg" "$([ -n "$hit" ] && echo true || echo false)" "$((d - s))" "${t0:-null}" "${t1:-null}" "$lines"
