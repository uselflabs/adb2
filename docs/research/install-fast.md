# Faster install of a changed debug APK (research, 2026-12-22)

Refs #69, #43. Legend as in `docs/PLAN.md`: [M] measured (saved run cited), [C] cited, [E] estimate.
AOSP citations are android-17.0.0_r2. The A04 runs Android 14, so its behaviour is claimed only where measured.

**Question.** Flutter runs `adb install -t -r app-debug.apk` for every changed build and already skips an unchanged APK by
sha1 (`flutter_tools/lib/src/android/android_device.dart`, `_installApp`, `isLatestBuildInstalled`) [C]. How can that be faster?

> **Warning: a connection lost late in an incremental update deletes the app and its data.** Android does this, not adb, so it
> applies to every incremental route: `adb install --incremental`, plain stock `adb install` with an `.idsig` beside the APK (the
> Gradle-only route of §3), and any adb2 route built on them. Seen on the A04 with Android 14, the only version tested; one cut also
> restarted the phone's Android system. Streamed installs whose client was killed kept the app and its data (5 of 5). Details in §4.

**Fastest route, with that risk.** Install incrementally, using the `.idsig` that Gradle can already write. On the A04 over USB 2.0, with a 165 MB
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

**Where stock's time goes** (same launch run): writing the APK into the session 4.3 s (the `phases` arm); Play Protect's
pre-install check about 1.4 s, against under 0.1 s for incremental; PackageManager's install step 1.2-1.5 s, and 1.6-1.9 s for
incremental, slightly longer than stock's [M]. Dexopt is skipped on both routes ("Skip dexopt"). The check and install-step
times per row are in `20261222-a04-usb2-launch/timeline.json`, taken from the device log, which is not committed because it
names other apps on the phone.

**Emulator** [M]: stock's two arms have medians of 618 and 531 ms in `20261222-emulator-split`, and its counted rows in
`20261222-emulator-launch` took 1027 and 911 ms. No route beats stock beyond noise. The host was loaded, so this shows no win
but does not rank the routes.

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
  stock itself go incremental. **It carries the data-loss risk of §4 too.** Otherwise adb2 looks in the Gradle folder. The first is the baseline adb2 has to be honest about.

## 4. Safety and fallback

### Losing the connection deletes the app

A04, Android 14, stock 37.0.0, updates of a 165 MB debug APK (cable run: 150 MB) that take about 3.5 s
(`bench/results/install-fast/20261222-a04-usb2-cut/cut.json`, functional runs, one phone) [M]:

| cut during an incremental update | app and data |
|---|---|
| cable pulled by hand (through adb2, #189 build) as the phone committed the install | deleted |
| stock alone: client and `inc-server` killed at 0.8 s | old build and data kept (1 of 1) |
| the same at 1.4, 1.8, 2.2 s | not valid: the phone was still busy with the previous cut and received no data |
| the same at 2.35, 2.6, 3.0 s | deleted (3 of 3); at 2.35 s `system_server` also crashed and restarted |
| only `inc-server` killed at 2.7 s (through adb2) | stock streams instead and prints `Success`, exit 0, **but the data is gone** (1 of 1) |
| Ctrl-C (SIGINT to the process group) at 2.8, 3.2 s (through adb2) | deleted (2 of 2) |
| control: streamed install, client killed at 2, 4, 5.5, 7, 8 s | app and data kept (5 of 5) |

- Five more runs through adb2 kept the data because the sender stayed alive: `--timeout` (2), SIGINT to adb2 only (2), screen off (1).
- **Window:** deletions were seen for cuts from 2.35 s to 3.2 s. The start is unknown: 0.8 s was safe once, and nothing between 0.8
  and 2.35 s was really tested. The log and the source together suggest it opens by about 1.5 s at the latest [E]. **Do not count on
  any moment of an update being safe.**
- **It can happen after the phone has marked the install as done** (0.5 s after, in the 3.2 s run). Do not unplug before the command
  has returned. A few seconds more is safer [E]: `inc-server` can outlive the client (`client/incremental.cpp:394-396`) [C].
- **Cause** [C]: when the data loader reports `DATA_LOADER_UNRECOVERABLE` after the session is ready,
  `PackageInstallerSession.onSystemDataLoaderUnrecoverable()` calls `deletePackageX` for all users (`android14-release`,
  `PackageInstallerSession.java:2283-2297`, `:4242-4249`). The phone's log shows that status (9), then the deletion.
- **Other versions:** the same method is in the AOSP release branches of Android 12, 13, 15 and 16 and in
  `android-17.0.0_r2` [C]. Android 11 gets to `deletePackageX` through `onStorageUnhealthy()` (`android11-release`, `:1582-1596`,
  `:2776-2783`) [C]. None of these was tested.
- **Not tested:** a late adb server restart and a phone reboot. Both cut the same connection.
- **To avoid it:** keep no `.idsig` beside the APK, or pass `--no-incremental`, or set `ADB_INSTALL_DEFAULT_INCREMENTAL=0` on the
  host (an explicit `--incremental` overrides it). From the source, not cut-tested: `client/adb_install.cpp:378-419`, `:438` [C]. The device setting `enable_adb_incremental_install_default` is no protection: on an API 37 emulator stock still went
  incremental with it set to `0` (not a saved run).

### Other risks

- **A stale `.idsig` is easy to miss.** Stock checks only that the tree size fits the file size (`validate_signature`,
  `client/incremental.cpp:140-157`), so a signature from another build of the same size passes. adb2 must hash the APK and compare the
  root hash before using a file it found elsewhere. Cost not measured.
- **Play Protect does less.** Its log says the pre-install scan is skipped for incremental installs, and AOSP notifies the
  verifier afterwards instead (`InstallPackageHelper.java:1748`). Users should be told.

| case | expected | status |
|---|---|---|
| no `.idsig`, or one that does not match | stock, before any byte is sent | to test |
| no `android.software.incremental_delivery` | stock, before any byte is sent | to test; A04 has v1, the emulator v2 [M] |
| the device refuses the session, or the app is a system app | stock's own default falls back to streaming | to test |
| the cable drops mid-stream | adb2 reports and does not retry; stock itself tries a streamed install first | tested on the A04: exit 1, but **a late cut deletes the app and its data** (above) |
| non-debuggable app | dexopt is skipped on incremental too (`DexOptHelper.java:380`), so first runs may be slower | to measure, or limit to debuggable apps |

## 5. Open

- Whether the data-loss risk rules the route out is a founder decision, pending on #69.
- n is 3 on one phone. The claim needs an `adb-bench` run with more rounds, and the A32 (the consumer's phone) is untested.
- What `enableV4Signing` adds to a build is not measured.
- WSL2 host: not tested.

## 6. Design: does this `.idsig` belong to this APK?

Holds for every way of enabling incremental. Reference: `bench/probes/install-fast/idsig_check.py`.

- **Layout** (`client/incremental_utils.cpp:140-159` [C]): `version` i32, `hashingInfo` (i32 length + bytes), `signingInfo` (same), tree size
  i32, tree. All little-endian. `hashingInfo` holds algorithm i32, log2 block size u8, salt and root hash (each i32 length + bytes).
- **Check:** SHA-256 over the APK in 4 KiB blocks (last one zero-padded), hash the digests level by level the
  same way until one is left, compare with the root hash. The reference checks only that. adb2 also requires the stored
  tree to equal the computed one, because stock sends it as is (`client/incremental_server.cpp:165-170`, `:361-394`) [C].
  Layout: `bench/probes/install-fast/idsig_tree.py`.
- **Accept** only version 2, SHA-256, 4 KiB blocks, an empty salt (fs-verity pads a salt, `V4Signature.java:54`, and
  `apksigner` writes none) and a 32-byte root. Anything else counts as "no `.idsig`".
- **Result on real Gradle files:** 7 of 7 cases as expected. Own signature matches (2 builds). Rejected: the other build's
  signature with an equal tree size (stock's size check accepts it), the same APK with one bit flipped, a truncated file, an unknown
  version, a missing file.
- **Not covered:** who signed. The device checks that.
- **A rewrite after the check:** stock gets a link to the APK's path, not the open file that was hashed. adb2 compares the
  file's size and times (and on Unix its inode) before and after hashing, when staging, and again just before starting stock. A
  rewrite after that last check is not seen, including while stock's `inc-server` is still reading; the device verifies the blocks
  it gets against the root.
- **Placement:** the parser and tree hashing are sans-IO, so they belong in `adb2-proto` (it already has `sha2`), with the reference cases as tests.
- **Cost:** one full read and hash of the APK per install. Not measured in Rust; the bench below has to include it.

## 7. Plan: the run that can back a claim

`launch.py` on the A04, release builds, same session. About 15 min of lease [E] (about 25 s per install, launch and check).

- **Arms:** stock, incremental, second stock; adb2's route is added once it exists. 10 rounds, order rotating.
- **Before:** `/data` >= 1.5 GB free, load1 < 8, no other emulator or audit running, battery and temperature recorded.
- **Counts only if:** both stock arms agree within 15% on every median, stddev is at most 25% of the mean, and at least 8 of 10
  rows per arm are counted. Otherwise rerun; no picking of rounds.
- **Report:** install call and install-to-first-frame separately, with the USB 2.0 label. Lead with the second: it is what a test run waits for.
- **Then:** the A32 when it is plugged in, and the fallback cases of §4 on the emulator and the A04.
