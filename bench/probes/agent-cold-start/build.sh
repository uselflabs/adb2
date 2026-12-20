#!/usr/bin/env bash
# Build the agent-cold-start probes into $OUT (default ./out): device binaries for arm64 Android
# (NDK clang, API 35), host binaries with the system cc.
set -euo pipefail
cd "$(dirname "$0")"
OUT=${OUT:-out}; mkdir -p "$OUT"
NDK=${NDK:-$HOME/Library/Android/sdk/ndk/28.2.13676358}
DCC="$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android35-clang"
for p in agentd oneshot secprobe; do "$DCC" -O2 -Wall -o "$OUT/$p" "$p.c"; done
for p in hostcli hostd tportcache; do cc -O2 -Wall -o "$OUT/$p" "$p.c"; done
ls -l "$OUT"
