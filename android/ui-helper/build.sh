#!/usr/bin/env bash
# Build the UI helper jar (dex inside a stored, fixed-timestamp zip) so the bytes depend only on the
# sources and the toolchain, and run the host-JVM self-test.
#
#   build.sh build [OUT.jar]   compile + d8 + zip; default OUT = crates/adb2-cli/assets/adb2-ui.jar
#   build.sh check             build to a temp file and `cmp` it with the committed jar (CI)
#   build.sh test              run test/SelfTest.java on the host JVM (pure Session class)
#
# Toolchain (CI pins the same): JDK 17, Android SDK build-tools 37.0.0, platform android-37.0.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}
BT=${BT:-$SDK/build-tools/37.0.0}
PLAT=${PLAT:-$SDK/platforms/android-37.0/android.jar}
COMMITTED=$REPO/crates/adb2-cli/assets/adb2-ui.jar
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

build() {
  local out=$1
  mkdir -p "$TMP/classes"
  # --release 11: the device runtime reads Java 11 bytecode (d8 desugars the rest); -g:none and
  # -parameters off keep the output free of paths and timestamps.
  javac --release 11 -g:none -Xlint:-options -cp "$PLAT" -d "$TMP/classes" "$HERE"/src/dev/adb2/ui/*.java
  find "$TMP/classes" -name '*.class' | LC_ALL=C sort > "$TMP/list"
  # shellcheck disable=SC2046
  "$BT/d8" --release --min-api 30 --lib "$PLAT" --output "$TMP" $(cat "$TMP/list")
  # Stored (no zlib: its output differs between versions) and a fixed 1980-01-01 timestamp.
  python3 -I - "$TMP/classes.dex" "$out" <<'PY'
import sys, zipfile
dex, out = sys.argv[1:3]
zi = zipfile.ZipInfo("classes.dex", date_time=(1980, 1, 1, 0, 0, 0))
zi.compress_type = zipfile.ZIP_STORED
zi.external_attr = 0o644 << 16
zi.create_system = 3
with zipfile.ZipFile(out, "w") as z:
    z.writestr(zi, open(dex, "rb").read())
PY
}

case "${1:-build}" in
  build)
    OUT=${2:-$COMMITTED}
    mkdir -p "$(dirname "$OUT")"
    build "$OUT"
    ls -l "$OUT"
    ;;
  check)
    build "$TMP/new.jar"
    cmp "$TMP/new.jar" "$COMMITTED"
    echo "jar matches the sources: $(shasum -a 256 "$COMMITTED" | cut -d' ' -f1)"
    ;;
  test)
    mkdir -p "$TMP/t"
    javac -Xlint:-options -d "$TMP/t" "$HERE/src/dev/adb2/ui/Session.java" "$HERE/src/dev/adb2/ui/Idle.java" "$HERE/test/SelfTest.java"
    java -Dui.src="$HERE/src/dev/adb2/ui" -cp "$TMP/t" SelfTest
    ;;
  *) echo "usage: $0 build [OUT] | check | test" >&2; exit 2 ;;
esac
