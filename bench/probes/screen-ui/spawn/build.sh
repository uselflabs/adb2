#!/usr/bin/env bash
# Build the #74 spawn probes: shotsrv.jar (dex) + libshotjni.so + libload (arm64, API 30).
# Needs JDK 17, Android SDK build-tools/platform 37, NDK 28.
set -euo pipefail
SDK=${ANDROID_HOME:-$HOME/Library/Android/sdk}
BT=${BT:-$SDK/build-tools/37.0.0}
PLAT=${PLAT:-$SDK/platforms/android-37.0/android.jar}
NDK=${NDK:-$SDK/ndk/28.2.13676358}
CC=$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android30-clang
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${OUT:-$HERE/out}
rm -rf "$OUT"; mkdir -p "$OUT/classes"
javac --release 11 -cp "$PLAT" -d "$OUT/classes" "$HERE/ShotSrv.java"
"$BT/d8" --min-api 30 --lib "$PLAT" --output "$OUT" "$OUT"/classes/*.class
( cd "$OUT" && zip -q shotsrv.jar classes.dex )
# 16 KB max-page-size so the .so also loads on 16 KB kernels (device-lab skill).
"$CC" -O2 -shared -fPIC -Wl,-z,max-page-size=16384 -o "$OUT/libshotjni.so" "$HERE/shotjni.c" -landroid -lnativewindow
"$CC" -O2 -Wl,-z,max-page-size=16384 -o "$OUT/libload" "$HERE/libload.c" -ldl
ls -l "$OUT"
