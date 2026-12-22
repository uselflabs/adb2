#!/usr/bin/env bash
# #74 exactness oracle for the resident capture routes. For each candidate: stock raw `screencap`
# before, candidate, stock after, all on the device; the candidate counts only when the two stock
# frames are identical (stock/stock control = screen was static). Plus a negative control: one
# pixel changed by one level in a copy must give diff_pixels=1, so the oracle can see +-1 diffs.
# ShotSrv stderr (init and per-shot timings, or the failure) is kept in <outdir>/shotsrv-stderr.txt.
# usage: exact.sh <serial> <outdir> [reps]   (ANDROID_ADB_SERVER_PORT must be set; probes pushed)
# With CANDIDATE set (a host command that writes one PNG to stdout, e.g. the #169 helper's shot), it
# replaces the ShotSrv routes: stock `screencap -p` before and after, the candidate between them.
# With ROUND_CHECK set too (a host command), it runs before each such round and, as `ROUND_CHECK check`,
# after it; a failure makes the round void, with the command's output as the reason.
set -euo pipefail
SER=$1; OUT=$2; REPS=${3:-3}
HERE=$(cd "$(dirname "$0")" && pwd)
PIXCMP=$HERE/../rawenc/target/release/pixcmp
a() { adb -s "$SER" "$@"; }
mkdir -p "$OUT"; T=$(mktemp -d)
# Frames are screen content (a borrowed phone's screen): delete device and host copies on any exit.
trap 'a shell "rm -f /data/local/tmp/e-b.raw /data/local/tmp/e-c.raw /data/local/tmp/e-a.raw /data/local/tmp/e-c.err" || true; rm -rf "$T"' EXIT
trap 'exit 130' INT TERM HUP
if [ -n "${KEEP_DIFFERING:-}" ] && [ "${ANDROID_ADB_SERVER_PORT:-}" = 5146 ]; then
  echo "KEEP_DIFFERING is refused on the phones' server" >&2; exit 2
fi
printf 'rep\tcandidate\tstock_before_vs_after\tcandidate_vs_stock_before\n' > "$OUT/exact.tsv"
# The negative control: one bit of one red byte (pixel 1000) flipped in a copy of a stock raw frame.
negative() {
  python3 -I - "$1" "$T/neg.raw" <<'PY'
import sys
b = bytearray(open(sys.argv[1], 'rb').read()); b[16 + 4 * 1000] ^= 1; open(sys.argv[2], 'wb').write(b)
PY
  printf 'negative-control\t1px+-1\t%s\n' "$("$PIXCMP" "$1" "$T/neg.raw")" >> "$OUT/exact.tsv"
}
if [ -n "${CANDIDATE:-}" ]; then
  for rep in $(seq 1 "$REPS"); do
    if [ -n "${ROUND_CHECK:-}" ] && ! why=$($ROUND_CHECK); then
      printf '%s\tvoid\t%s\t-\n' "$rep" "$why" >> "$OUT/exact.tsv"; continue
    fi
    a exec-out screencap -p > "$T/b.png"
    $CANDIDATE > "$T/c.png"
    a exec-out screencap -p > "$T/a.png"
    # pixcmp exits non-zero on a difference, which is a result here
    bracket=$("$PIXCMP" "$T/b.png" "$T/a.png") || true
    diff=$("$PIXCMP" "$T/b.png" "$T/c.png") || true
    kind=candidate
    if [ -n "${ROUND_CHECK:-}" ] && ! why=$($ROUND_CHECK check); then kind="void after: $why"; fi
    where=
    case $diff in *'"identical":false'*) where=$(python3 -I "$HERE/bbox.py" "$T/b.png" "$T/c.png") || where="bbox failed" ;; esac
    printf '%s\t%s\t%s\t%s\t%s\n' "$rep" "$kind" "$bracket" "$diff" "$where" >> "$OUT/exact.tsv"
    # A count alone does not say where two frames differ. Opt-in: frames are screen content, so
    # never set KEEP_DIFFERING on a phone, and do not commit what it saves.
    if [ -n "${KEEP_DIFFERING:-}" ]; then
      case $diff in *'"identical":false'*) for f in b c a; do cp "$T/$f.png" "$OUT/differ-$rep-$f.png"; done ;; esac
    fi
  done
  a exec-out screencap > "$T/b.raw"
  negative "$T/b.raw"
  cat "$OUT/exact.tsv"
  exit 0
fi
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
negative "$T/e-b.raw"
cat "$OUT/exact.tsv"
