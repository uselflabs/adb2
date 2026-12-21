#!/usr/bin/env bash
# Fail if any PT_LOAD segment of the given ELF files is aligned below 0x4000 (16 KB): such an agent
# segfaults at start on a 16 KB page-size device (#104). Usage: tools/check-agent-align.sh FILE...
# readelf: $LLVM_READELF, else llvm-readelf from $ANDROID_NDK_HOME (or the newest NDK in the SDK).
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: $0 ELF..." >&2; exit 2; }
if [ -z "${LLVM_READELF:-}" ]; then
  SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$([ -d "$HOME/Library/Android/sdk" ] && echo "$HOME/Library/Android/sdk" || echo "$HOME/Android/Sdk")}}
  NDK=${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}
  LLVM_READELF=$(ls "$NDK"/toolchains/llvm/prebuilt/*/bin/llvm-readelf 2>/dev/null | head -1)
fi
[ -x "${LLVM_READELF:-}" ] || { echo "llvm-readelf not found; set LLVM_READELF or ANDROID_NDK_HOME" >&2; exit 2; }
bad=0
for f in "$@"; do
  # program header line: Type Offset VirtAddr PhysAddr FileSiz MemSiz Flg Align  (-W: one line each)
  aligns=$("$LLVM_READELF" -lW "$f" | awk '$1 == "LOAD" { print $NF }')
  [ -n "$aligns" ] || { echo "FAIL $f: no PT_LOAD segments found"; bad=1; continue; }
  for a in $aligns; do
    if [ $((a)) -lt $((0x4000)) ]; then echo "FAIL $f: PT_LOAD p_align $a < 0x4000"; bad=1; fi
  done
  [ $bad = 0 ] && echo "ok   $f: PT_LOAD p_align $(echo $aligns | tr '\n' ' ')"
done
exit $bad
