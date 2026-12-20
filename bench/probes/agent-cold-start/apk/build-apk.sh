#!/usr/bin/env bash
# Build out/secprobe.apk (debuggable, INTERNET, one Activity) with javac + d8 + aapt2 + apksigner
# and a throwaway key.
set -euo pipefail
cd "$(dirname "$0")"; OUT=$PWD/../${OUT:-out}; mkdir -p "$OUT/apk-build"
SDK=${ANDROID_HOME:-$HOME/Library/Android/sdk}; BT=$SDK/build-tools/37.0.0; JAR=$SDK/platforms/android-37.0/android.jar
B=$OUT/apk-build; rm -rf "$B"/*; mkdir -p "$B/classes"
javac -source 17 -target 17 -nowarn -cp "$JAR" -d "$B/classes" src/dev/adb2/secprobe/Main.java
"$BT/d8" --min-api 30 --lib "$JAR" --output "$B" $(find "$B/classes" -name '*.class')
"$BT/aapt2" link -o "$B/unsigned.apk" --manifest AndroidManifest.xml -I "$JAR" --min-sdk-version 30 --target-sdk-version 37
(cd "$B" && zip -q unsigned.apk classes.dex)
[ -f "$OUT/probe.ks" ] || keytool -genkeypair -keystore "$OUT/probe.ks" -storepass probepass -keypass probepass -alias p -keyalg RSA -keysize 2048 -validity 365 -dname CN=probe >/dev/null 2>&1
"$BT/zipalign" -f 4 "$B/unsigned.apk" "$B/aligned.apk"
"$BT/apksigner" sign --ks "$OUT/probe.ks" --ks-pass pass:probepass --out "$OUT/secprobe.apk" "$B/aligned.apk"
echo "$OUT/secprobe.apk"
