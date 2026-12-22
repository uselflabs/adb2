# Faster install of a changed debug APK (research, 2026-12-22)

Refs #69, #43. Legend as in `docs/PLAN.md`: [M] measured (saved run cited), [C] cited, [E] estimate.
AOSP citations are android-17.0.0_r2. The A04 runs Android 14, so its behaviour is claimed only where measured.

**Question.** Flutter runs `adb install -t -r app-debug.apk` for every changed build and already skips an unchanged APK by
sha1 (`flutter_tools/lib/src/android/android_device.dart`, `_installApp`, `isLatestBuildInstalled`) [C]. How can that be faster?

**Answer.** Install incrementally, using the `.idsig` that Gradle can already write. On the A04 over USB 2.0, with a 165 MB
Flutter debug APK, the install call drops from 8.4 s to 3.5 s (**2.4x**), and install plus first Dart frame from
19.0-20.0 s to 14.1 s (**1.35-1.42x**) [M]. The first launch is not slower, so the cost is removed and not moved.
Skipping stock's extra round trip and sending only the changed bytes are both dropped: neither attacks the real cost.

## 1. Measurements

Fixture: a `flutter create` app, two debug builds that differ in one Dart string, same key. Every timed install switches to the
other build. Checked after each one: sha256 of the device's `base.apk`, and a file in the app's data that must survive. All passed.

**A04, USB 2.0, first frame** (`bench/results/install-fast/20261222-a04-usb2-launch`, medians, rows with load1 < 8) [M]:

| arm | n | install call | launch to first frame | total |
|---|---|---|---|---|
| stock | 3 | 8420 ms | 11257 ms | 20000 ms |
| stock (second arm) | 3 | 8468 ms | 10408 ms | 18983 ms |
| stock `--incremental` | 3 | **3540 ms** | 10318 ms | **14068 ms** |
| create / write / commit by hand | 2 | 8057 ms (write 4284, commit 3694) | 10528 ms | 18842 ms |

The two stock arms differ by 1% (install) and 5% (total). `adb inc-server` had exited when the call returned, 3 of 3 times.

**A04, routes** (`20261222-a04-usb2-split`, n=3, 150-165 MB) [M]. Exploratory: load1 was 7.5-9.6 in the last round.

| route | median |
|---|---|
| stock / second stock arm | 9325 / 9239 ms |
| no incremental probe (`ADB_INSTALL_DEFAULT_INCREMENTAL=0`) | 9968 ms |
| `adb push` alone (the link) | 2602 ms |
| bytes already on the device, streamed into the session | 8574 ms |
| `pm install` of a file on the device | 10417 ms |
| `--fastdeploy` | 8578 ms |
| `--incremental` | 3663 ms |

**Where stock's time goes** (device log of the same launch run; the log is not committed because it names other apps on the phone):
writing the APK into the session 4.3 s; Play Protect's pre-install check about 1.4 s, against under 0.1 s for incremental;
PackageManager's install step 1.2-1.5 s. Dexopt is skipped on both routes ("Skip dexopt").

**Emulator** (`20261222-emulator-split`, `20261222-emulator-launch`): stock takes 0.5-0.6 s and no route beats it beyond noise.
The host was loaded, so this shows no win but does not rank the routes.

## 2. Approaches

| # | approach | angle | verdict |
|---|---|---|---|
| 1 | Skip the `settings get` round trip when there is no `.idsig` | protocol | drop: no measurable gain on either device [M] |
| 2 | Delta: rebuild the APK on the device, send ~10% | avoiding work | drop: with zero bytes sent it is still 8.6 s [M] |
| 3 | Stock `--fastdeploy` | avoiding work | drop: 8.6 s [M], same reason as 2 |
| 4 | Compress the stream | transport | drop [E]: the link is 2.6 s of ~9 s, and APK entries are mostly deflated |
| 5 | **Incremental, with Gradle's `.idsig`** | Android framework, incfs | **lead: 2.4x install [M]** |
| 6 | adb2 signs v4 itself | host | not pursued: it needs the user's signing key |
| 7 | Skip Play Protect's check by flag or setting | framework | not pursued: ~1.4 s, but it weakens a protection on the user's phone |
| 8 | Skip an identical APK | avoiding work | no gain for Flutter, which already does it; it would change what `install` does |

## 3. Who has the `.idsig`

- `enableV4Signing = true` in the debug `signingConfig` makes Gradle write `build/app/outputs/apk/debug/app-debug.apk.idsig`.
- Flutter copies only the APK, byte-identical, to `build/app/outputs/flutter-apk/` and installs that copy. Stock looks for
  `<apk>.idsig` beside it (`client/incremental.cpp:203`), finds none, and streams.
- So there are two ways to use it, **and the first needs no adb2**: a Gradle step that copies the `.idsig` beside the APK makes
  stock itself go incremental. Otherwise adb2 looks in the Gradle folder. The first is the baseline adb2 has to be honest about.

## 4. Safety and fallback

- **A stale `.idsig` is the main risk.** Stock checks only that the tree size fits the file size (`validate_signature`,
  `client/incremental.cpp:140-157`), so a signature from another build of the same size passes. adb2 must hash the APK and compare the
  root hash before using a file it found elsewhere. Cost not measured.
- **Play Protect does less.** Its log says the pre-install scan is skipped for incremental installs, and AOSP notifies the
  verifier afterwards instead (`InstallPackageHelper.java:1748`). Users should be told.

| case | expected | status |
|---|---|---|
| no `.idsig`, or one that does not match | stock, before any byte is sent | to test |
| no `android.software.incremental_delivery` | stock, before any byte is sent | to test; A04 has v1, the emulator v2 [M] |
| the device refuses the session, or the app is a system app | stock's own default falls back to streaming | to test |
| the cable drops mid-stream | report, never retry | to test |
| non-debuggable app | dexopt is skipped on incremental too (`DexOptHelper.java:380`), so first runs may be slower | to measure, or limit to debuggable apps |

## 5. Open

- n is 3 on one phone. The claim needs an `adb-bench` run with more rounds, and the A32 (the consumer's phone) is untested.
- What `enableV4Signing` adds to a build is not measured.
- WSL2 host: not tested.
