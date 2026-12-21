# #74 on-device split of a process start (runs ON the device: `adb shell sh /data/local/tmp/split-dev.sh N`).
# Device-side wall clock (toybox date +%s%N) so the adb round trip is not in the numbers.
# Read-only: runs no settings change and writes only under /data/local/tmp.
N=${1:-10}
T=/data/local/tmp
med() { sort -n | awk '{a[NR]=$1} END {m=(NR%2)?a[(NR+1)/2]:(a[NR/2]+a[NR/2+1])/2; printf "median_ms=%.1f min=%.1f max=%.1f n=%d", m, a[1], a[NR], NR}'; }
run() {
  label=$1; shift
  i=0; : > $T/split.t
  while [ $i -lt $N ]; do
    s=$(date +%s%N); "$@" >/dev/null 2>&1; e=$(date +%s%N)
    echo $(( (e - s) / 1000 )) | awk '{print $1/1000}' >> $T/split.t; i=$((i+1))
  done
  printf '%s\t%s\n' "$label" "$(med < $T/split.t)"
}
echo "load: $(cat /proc/loadavg)"
run "toybox true" toybox true
run "sh -c :" sh -c :
run "wm size (cmd, binder)" wm size
run "screencap -h" screencap -h
run "screencap raw" screencap
[ -x $T/libload ] && run "libload libbinder+libui+libgui" $T/libload libbinder.so libui.so libgui.so
[ -x $T/libload ] && run "libload libhwui" $T/libload libhwui.so
[ -x $T/libload ] && run "libload libjnigraphics" $T/libload libjnigraphics.so
[ -f $T/shotsrv.jar ] && run "java one-shot ShotSrv once sf cpu" sh -c "CLASSPATH=$T/shotsrv.jar app_process /system/bin ShotSrv once sf cpu"
echo "--- toybox time (user/sys) ---"
for c in "screencap -h" "screencap" "toybox true"; do for i in 1 2 3; do printf '%s\t' "$c"; toybox time -v $c 2>&1 >/dev/null | grep -E "Real|User|System|Max RSS|Minor" | tr '\n' ' '; echo; done; done
echo "load: $(cat /proc/loadavg)"
rm -f $T/split.t
