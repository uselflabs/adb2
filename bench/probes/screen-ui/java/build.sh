#!/usr/bin/env bash
# Build adb2-ui.jar (dex) for the screen-ui probe. Needs JDK 17 and Android SDK build-tools/platform.
set -euo pipefail
SDK=${ANDROID_HOME:-$HOME/Library/Android/sdk}
BT=${BT:-$SDK/build-tools/37.0.0}
PLAT=${PLAT:-$SDK/platforms/android-37.0/android.jar}
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${OUT:-$HERE/out}
rm -rf "$OUT"; mkdir -p "$OUT/classes"
javac --release 11 -cp "$PLAT" -d "$OUT/classes" "$HERE/Adb2Ui.java"
"$BT/d8" --min-api 30 --lib "$PLAT" --output "$OUT" "$OUT"/classes/*.class
( cd "$OUT" && rm -f adb2-ui.jar && zip -q adb2-ui.jar classes.dex )
ls -l "$OUT/adb2-ui.jar"
