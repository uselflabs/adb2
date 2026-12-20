#!/usr/bin/env bash
# Compressibility of typical push/pull payloads (host-side, deterministic ratios).
# Ratio = compressed/original. Usage: compress_ratio.sh FIXTURE_DIR > ratios.md
set -euo pipefail
cd "$1"
echo "| payload | bytes | zstd -1 | zstd -3 | lz4 -1 | brotli -q 1 |"
echo "|---|---:|---:|---:|---:|---:|"
for f in rand100.bin apk100.bin text.bin screen.png.bin; do
  [ -f "$f" ] || continue
  n=$(stat -f %z "$f")
  r() { echo "scale=3; $1/$n" | bc; }
  z1=$(zstd -1 -c -q "$f" | wc -c); z3=$(zstd -3 -c -q "$f" | wc -c)
  l=$(lz4 -1 -c -q "$f" | wc -c); b=$(brotli -q 1 -c "$f" | wc -c)
  echo "| $f | $n | $(r $z1) | $(r $z3) | $(r $l) | $(r $b) |"
done
# Small-file tree as one stream (what a tar route could compress):
tar -cf - small | zstd -3 -c -q | wc -c | awk '{printf "| small/ tree as tar | 4096000 | - | %.3f | - | - |\n", $1/4096000}'
