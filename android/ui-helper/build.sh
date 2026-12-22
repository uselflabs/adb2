#!/usr/bin/env bash
# Build the UI helper jar (dex and the capture library inside a stored, fixed-timestamp zip) so the
# bytes depend only on the sources and the toolchain, and run the host-JVM self-test.
#
#   build.sh build [OUT.jar]   compile + d8 + zip; default OUT = crates/adb2-cli/assets/adb2-ui.jar
#   build.sh check             build to a temp file and `cmp` it with the committed jar (CI)
#   build.sh test              run test/SelfTest.java on the host JVM (the classes without android.*
#                              imports, and source pins on the wiring of those with them)
#
# Toolchain (CI pins the same): JDK 17, Android SDK build-tools 37.0.0, platform android-37.0,
# NDK 28.2.13676358, the Rust of rust-toolchain.toml with both Android targets.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}
BT=${BT:-$SDK/build-tools/37.0.0}
PLAT=${PLAT:-$SDK/platforms/android-37.0/android.jar}
NDK=${NDK:-$SDK/ndk/28.2.13676358}
case $(uname -s) in Darwin) HOST_TAG=darwin-x86_64 ;; *) HOST_TAG=linux-x86_64 ;; esac
NDKBIN=$NDK/toolchains/llvm/prebuilt/$HOST_TAG/bin
COMMITTED=$REPO/crates/adb2-cli/assets/adb2-ui.jar
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# libadb2shot.so (crates/adb2-shot) for the ABIs adb2-agent ships, into $TMP/lib/<abi>/.
native() {
  local pair target abi var f flags sysroot
  # a fresh target directory: cargo would not rebuild for a changed wrapper
  local sep=$'\x1f' dir=$TMP/target cargo_home=${CARGO_HOME:-$HOME/.cargo}
  sysroot=$(cd "$REPO" && rustc --print sysroot)
  # -z defs: an import no linked library exports fails here, not in System.load on a device.
  # 16 KB segments for 16 KB kernels; icf and RELR (API 30+) only shrink it. No build paths and no
  # build id: the bytes must not depend on where it was built.
  flags=-Clink-arg=-Wl,-z,max-page-size=16384
  for f in -Clink-arg=-Wl,-z,defs -Clink-arg=-Wl,--build-id=none -Clink-arg=-Wl,--icf=all -Clink-arg=-Wl,--pack-dyn-relocs=relr \
    "--remap-path-prefix=$sysroot=/rust" "--remap-path-prefix=$cargo_home=/cargo" "--remap-path-prefix=$REPO=/adb2" "--remap-path-prefix=$dir=/target"; do
    flags+=$sep$f
  done
  for pair in aarch64-linux-android:arm64-v8a x86_64-linux-android:x86_64; do
    target=${pair%:*}
    abi=${pair#*:}
    var=CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_LINKER
    (cd "$REPO" && env "$var=$NDKBIN/${target}30-clang" CARGO_ENCODED_RUSTFLAGS="$flags" CARGO_TARGET_DIR="$dir" \
      RUSTC_WRAPPER="$HERE/rustc-stable-metadata.sh" \
      cargo build --locked -p adb2-shot --profile shot --target "$target")
    mkdir -p "$TMP/lib/$abi"
    # .comment names the compilers of the NDK's own objects, which differ between its macOS and
    # Linux packages; nothing reads it
    "$NDKBIN/llvm-objcopy" --remove-section=.comment "$dir/$target/shot/libadb2shot.so" "$TMP/lib/$abi/libadb2shot.so"
  done
  LLVM_READELF=$NDKBIN/llvm-readelf "$REPO/tools/check-agent-align.sh" "$TMP"/lib/*/libadb2shot.so
}

build() {
  local out=$1
  native
  mkdir -p "$TMP/classes"
  # --release 11: the device runtime reads Java 11 bytecode (d8 desugars the rest); -g:none and
  # -parameters off keep the output free of paths and timestamps.
  javac --release 11 -g:none -Xlint:-options -cp "$PLAT" -d "$TMP/classes" "$HERE"/src/dev/adb2/ui/*.java
  find "$TMP/classes" -name '*.class' | LC_ALL=C sort > "$TMP/list"
  # shellcheck disable=SC2046
  "$BT/d8" --release --min-api 30 --lib "$PLAT" --output "$TMP" $(cat "$TMP/list")
  # Stored (no zlib: its output differs between versions) and a fixed 1980-01-01 timestamp. The
  # libraries start on a 16 KB boundary of the file, so the linker maps them straight from the jar
  # (System.load("<jar>!/lib/<abi>/libadb2shot.so")).
  python3 -I "$HERE/mkjar.py" "$TMP" "$out"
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
    javac -Xlint:-options -d "$TMP/t" "$HERE/src/dev/adb2/ui/Session.java" "$HERE/src/dev/adb2/ui/Idle.java" \
      "$HERE/src/dev/adb2/ui/ShotRules.java" \
      "$HERE/src/dev/adb2/ui/Lifetime.java" "$HERE/test/SelfTest.java"
    java -Dui.src="$HERE/src/dev/adb2/ui" -cp "$TMP/t" SelfTest
    ;;
  *) echo "usage: $0 build [OUT] | check | test" >&2; exit 2 ;;
esac
