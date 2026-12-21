#!/usr/bin/env bash
# #74 exactness oracle for the resident capture routes. For each candidate: stock raw `screencap`
# before, candidate, stock after, all on the device; the candidate counts only when the two stock
# frames are identical (stock/stock control = screen was static). Plus a negative control: one
# pixel changed by one level in a copy must give diff_pixels=1, so the oracle can see +-1 diffs.
# ShotSrv stderr (init and per-shot timings, or the failure) is kept in <outdir>/shotsrv-stderr.txt.
# usage: exact.sh <serial> <outdir> [reps]   (ANDROID_ADB_SERVER_PORT must be set; probes pushed)
set -euo pipefail
SER=$1; OUT=$2; REPS=${3:-3}
HERE=$(cd "$(dirname "$0")" && pwd)
PIXCMP=$HERE/../rawenc/target/release/pixcmp
a() { adb -s "$SER" "$@"; }
mkdir -p "$OUT"; T=$(mktemp -d)
# Frames are screen content (a borrowed phone's screen): delete device and host copies on any exit.
trap 'a shell "rm -f /data/local/tmp/e-b.raw /data/local/tmp/e-c.raw /data/local/tmp/e-a.raw /data/local/tmp/e-c.err" || true; rm -rf "$T"' EXIT
printf 'rep\tcandidate\tstock_before_vs_after\tcandidate_vs_stock_before\n' > "$OUT/exact.tsv"
for rep in $(seq 1 "$REPS"); do
  for c in wm:cpu wm:gpu sf:cpu sf:gpu; do
    r=${c%:*}; k=${c#*:}
    a shell "cd /data/local/tmp; screencap > e-b.raw; CLASSPATH=/data/local/tmp/shotsrv.jar app_process /system/bin ShotSrv once $r $k > e-c.raw 2>e-c.err || { cat e-c.err >&2; exit 1; }; screencap > e-a.raw"
    for f in e-b e-c e-a; do a pull /data/local/tmp/$f.raw "$T/$f.raw" >/dev/null; done
    a shell 'cat /data/local/tmp/e-c.err' >> "$OUT/shotsrv-stderr.txt"
    cp "$T/e-c.raw" "$T/last-$r-$k.raw"
    printf '%s\t%s\t%s\t%s\n' "$rep" "$r-$k" "$("$PIXCMP" "$T/e-b.raw" "$T/e-a.raw")" "$("$PIXCMP" "$T/e-b.raw" "$T/e-c.raw")" >> "$OUT/exact.tsv"
  done
done
# Same route, both readbacks (last rep): separates the route's effect from the readback's.
for r in wm sf; do
  printf 'readback-only\t%s-cpu vs %s-gpu\t%s\n' "$r" "$r" "$("$PIXCMP" "$T/last-$r-cpu.raw" "$T/last-$r-gpu.raw")" >> "$OUT/exact.tsv"
done
# Negative control: flip the lowest bit of one red byte (pixel 1000) in a copy of the last stock frame.
python3 - "$T/e-b.raw" "$T/neg.raw" <<'PY'
import sys
b = bytearray(open(sys.argv[1], 'rb').read()); b[16 + 4 * 1000] ^= 1; open(sys.argv[2], 'wb').write(b)
PY
printf 'negative-control\t1px+-1\t%s\n' "$("$PIXCMP" "$T/e-b.raw" "$T/neg.raw")" >> "$OUT/exact.tsv"
cat "$OUT/exact.tsv"
