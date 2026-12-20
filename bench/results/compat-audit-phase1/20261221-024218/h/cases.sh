#!/usr/bin/env bash
# usage: cases.sh <label> <port> <serial> <kind emu|phone> <outdir> ; cases in cases.common / cases.emu
set -u
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_JSON ADB2_STOCK_ADB ADB2_PASSTHROUGH_DEPTH
H=$(cd "$(dirname "$0")" && pwd)
LABEL=$1 P=$2 S=$3 KIND=$4 OUT=$5; EMPTY=${EMPTY:-5149}
ADB2=${ADB2:?}; STOCK=adb
export ANDROID_ADB_SERVER_PORT=$P ADB_USB=0 ADB_MDNS=0
mkdir -p "$OUT/tmp"; T=$OUT/tmp
DEVDIR=/data/local/tmp/adb2-compat
TID=$($STOCK devices -l | awk -v s="$S" '$1==s{for(i=1;i<=NF;i++) if($i ~ /^transport_id:/){sub("transport_id:","",$i);print $i}}')
[ -n "$TID" ] || { echo "device $S not visible on $P" > "$OUT/SKIPPED"; echo "SKIP: $S not visible on $P"; exit 0; }
$STOCK -s $S shell "mkdir -p $DEVDIR; head -c 52428800 /dev/urandom > $DEVDIR/r50; head -c 4096 /dev/urandom > $DEVDIR/r4k"
DEVSHA=$($STOCK -s $S shell "sha256sum $DEVDIR/r50" | awk '{print $1}')
echo "$DEVSHA" > "$T/r50.sha"
head -c 10485760 /dev/urandom > "$T/in10m"
SS="-s $S"; L100=$(head -c 100000 /dev/zero | tr '\0' a)
export H T S P SS TID DEVDIR EMPTY L100
run_case() {
  local name=$1 cmd=$2 who bin d=$OUT/$name
  mkdir -p "$d"; printf '%s\n' "$cmd" > "$d/cmd"
  for who in adb2 stock; do
    [ $who = adb2 ] && bin=$ADB2 || bin=$STOCK
    rm -f "$d/via.$who"
    A=$bin ADB2_VIA_LOG=$d/via.$who perl "$H/wrap.pl" "$d/meta.$who" ${CASE_LIM:-90} bash -c "$cmd" </dev/null >"$d/out.$who" 2>"$d/err.$who"
  done
  local v=SAME r1 r2
  cmp -s "$d/out.adb2" "$d/out.stock" || v=DIFF-stdout
  cmp -s "$d/err.adb2" "$d/err.stock" || v="${v/SAME/DIFF}-stderr"
  r1=$(sed 's/ t=.*//' "$d/meta.adb2"); r2=$(sed 's/ t=.*//' "$d/meta.stock")
  [ "$r1" = "$r2" ] || v="${v/SAME/DIFF}-rc"
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$v" "$name" "$r1" "$r2" "$(sed 's/.*t=\([0-9.]*\).*/\1/' "$d/meta.adb2")/$(sed 's/.*t=\([0-9.]*\).*/\1/' "$d/meta.stock")" "$(sort "$d/via.adb2" 2>/dev/null | uniq -c | tr -s ' \n' ' ')" "$(wc -c <"$d/out.adb2" | tr -d ' ')/$(wc -c <"$d/out.stock"|tr -d ' ')" "$(wc -c <"$d/err.adb2"|tr -d ' ')/$(wc -c <"$d/err.stock"|tr -d ' ')" | tee -a "$OUT/results.tsv"
}
printf 'verdict\tcase\trc_adb2\trc_stock\tsecs_a2/stock\tvia(adb2)\tout_bytes\terr_bytes\n' > "$OUT/results.tsv"
while IFS=' ' read -r name cmd; do
  case $name in ''|\#*) continue;; esac
  case $name in emu:*) [ $KIND = emu ] || continue; name=${name#emu:};; esac
  case $name in slow:*) CASE_LIM=15; name=${name#slow:};; *) CASE_LIM=90;; esac
  CASE_LIM=$CASE_LIM run_case "$name" "$cmd"
done < "${CASES:-$H/cases.common}"
# cleanup device
$STOCK -s $S shell "rm -rf $DEVDIR"
