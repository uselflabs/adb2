#!/usr/bin/env bash
# Auditor extra (PR #137): stock adb running the SAME one-call batched script native sends
# (helper::script format, fixed sentinel) vs adb2 --via native, both through an identical sh wrapper.
# Order: stock1, native, stock2 (drift gate). Usage: S=emulator-5570 PORT=5136 BIN=... OUT=... batched_extra.sh
set -uo pipefail
export ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_VIA_LOG ADB2_STOCK_ADB
mkdir -p "$OUT"/{batched-stock-1,batched-native,batched-stock-2,bytes}
SEN=ADB2AUDITSENTINEL
python3 -I - "$SEN" "$OUT/recipe-named.txt" > "$OUT/batched-script.txt" <<'PY'
import sys
sen=sys.argv[1]
secs=[("model","getprop ro.product.model"),("sdk","getprop ro.build.version.sdk"),("release","getprop ro.build.version.release"),("abi","getprop ro.product.cpu.abi"),("locale_persist","getprop persist.sys.locale"),("locale_product","getprop ro.product.locale"),("wm_size","wm size"),("wm_density","wm density"),("battery","dumpsys battery"),("ime","settings get secure default_input_method"),("uptime","cat /proc/uptime"),("data_df","df -k /data"),("foreground","dumpsys activity activities | grep ResumedActivity | head -2")]
s=""
for n,c in secs:
    s+="echo '%s B %s'; ( %s\n) 2>/dev/null; c=$?; echo; echo \"%s E %s $c\"; " % (sen,n,c,sen,n)
sys.stdout.write(s)
open(sys.argv[2],"w").write("".join("%s %s\n"%(n,c) for n,c in secs))
PY
printf '#!/bin/sh\nexec adb -P %s -s %s shell -n "$(cat %s)" >/dev/null\n' "$PORT" "$S" "$OUT/batched-script.txt" > "$OUT/stock-batched.sh"
printf '#!/bin/sh\nexec %s -P %s -s %s --via native info >/dev/null\n' "$BIN" "$PORT" "$S" > "$OUT/native-wrapped.sh"
chmod +x "$OUT"/stock-batched.sh "$OUT"/native-wrapped.sh
# bytes: each stable section of one batched stock call vs the same command as its own adb shell call
adb -P $PORT -s $S shell -n "$(cat $OUT/batched-script.txt)" > "$OUT/bytes/batched.out"
for n in model sdk release abi locale_persist locale_product wm_size wm_density ime; do
  c=$(python3 -I -c 'import sys;d=dict(l.split(" ",1) for l in open(sys.argv[1]).read().splitlines());print(d[sys.argv[2]])' "$OUT/recipe-named.txt" $n)
  adb -P $PORT -s $S shell -n "$c" > "$OUT/bytes/$n.single"
  python3 -I -c 'import sys;o=open(sys.argv[1],"rb").read();s,n=sys.argv[2].encode(),sys.argv[3].encode();b=o.split(s+b" B "+n+b"\n",1)[1].split(b"\n"+s+b" E "+n+b" ",1)[0];sys.stdout.buffer.write(b)' "$OUT/bytes/batched.out" $SEN $n > "$OUT/bytes/$n.batched"
  if cmp -s "$OUT/bytes/$n.single" "$OUT/bytes/$n.batched"; then echo "$n same" ; else echo "$n DIFF"; fi
done > "$OUT/bytes/cmp.txt"
waitload() { while :; do pgrep -x rustc >/dev/null && { sleep 15; continue; }; l=$(sysctl -n vm.loadavg | awk '{print $2}'); awk -v l=$l 'BEGIN{exit !(l<8)}' && return; sleep 20; done; }
for d in batched-stock-1:stock-batched batched-native:native-wrapped batched-stock-2:stock-batched; do
  waitload; dir=${d%%:*}; sc=${d##*:}
  hyperfine -w 3 -r 30 --export-json "$OUT/$dir/info.json" "$OUT/$sc.sh" >> "$OUT/hyperfine-batched.log" 2>&1
  echo "load after $dir: $(sysctl -n vm.loadavg)" >> "$OUT/env-batched.txt"
done
