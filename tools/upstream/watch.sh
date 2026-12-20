#!/usr/bin/env bash
# Upstream watch: what changed in Google's adb since the revision adb2 is pinned to?
#   tools/upstream/watch.sh            # compare pinned rev vs newest android-* release tag
#   tools/upstream/watch.sh <ref>      # compare pinned rev vs any ref/tag/sha
# Exit 0 = no protocol-relevant change, 1 = changes found (review them), 2 = error.
# Public AOSP adb source now ships as release tags (android-NN.0.0_rN); `main` stopped moving in
# 2025-03, and the installed platform-tools binary (37.x) is ahead of the newest public source.
# So: source diffs tell us WHAT to look at; the installed stock binary stays the behavioural
# oracle (bench/run.sh BENCH_VERIFY_ONLY=1, compat-auditor).
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=https://android.googlesource.com/platform/packages/modules/adb
PIN=$(grep -E '^sha=' "$HERE/PINNED" | cut -d= -f2)
TARGET=${1:-$(git ls-remote --tags "$REPO" 'android-*' | awk '{print $2}' | sed 's|refs/tags/||' | grep -E '^android-[0-9]+\.[0-9.]+_r[0-9]+$' | sort -V | tail -1)}
FILES=(adb.h file_sync_protocol.h shell_protocol.h transport.cpp client/adb_install.cpp client/file_sync_client.cpp
       client/adb_client.cpp docs/dev/services.md docs/dev/sync.md docs/dev/protocol.md)
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
fetch() { curl -sf "$REPO/+/$1/$2?format=TEXT" | base64 -d > "$3" 2>/dev/null || : > "$3"; }
echo "pinned: $PIN"; echo "target: $TARGET"; echo "installed: $(adb version 2>/dev/null | sed -n 2p)"
changed=0
for f in "${FILES[@]}"; do
  fetch "$PIN" "$f" "$W/a"; fetch "$TARGET" "$f" "$W/b"
  if ! cmp -s "$W/a" "$W/b"; then changed=1; echo "== CHANGED: $f ($(diff "$W/a" "$W/b" | grep -c '^[<>]') lines)"; diff -u "$W/a" "$W/b" | grep -E '^[+-]' | grep -vE '^(\+\+\+|---)' | grep -E 'kFeature|#define|constexpr|ID_|A_[A-Z]{4}|MAX_|"[a-z_]+:' | head -20; fi
done
[ $changed = 0 ] && echo "no changes in watched files"
# feature list advertised by the installed stock client, for comparison with transport.cpp
exit $changed
