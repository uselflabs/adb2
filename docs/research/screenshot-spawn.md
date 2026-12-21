# Screenshot: removing the per-shot `screencap` start (research, 2026-12-21)

Refs #74, #43. Legend as in `docs/PLAN.md`: [M] measured (saved run cited), [C] cited (source given), [E] estimate.
Background: `docs/research/screen-ui.md` (approaches A–I, the `rawenc`/`pixcmp`/`ab.py` probes).

**Question.** On the Samsung A04 (SDK 34, USB 2.0) the fast route `shell -T 'screencap | png-fast'` is pixel-identical but
missed its 2× gate on both scenes (home 1.89×, Settings 1.36×). Most of what is left is the start of the `screencap` process itself: `screencap -h`,
which captures nothing, costs ~500 ms there. Why, and how do we remove or hide that cost without losing exact pixels?

**Answer.**

1. **Cause: dynamic linking.** `screencap` links `libhwui` and `libjnigraphics`, which pull in the framework's whole
   native graph: **259 shared objects, ~153k relocations and 952 constructors**. They are linked at every exec before `main` runs.
   - On the emulator, **90–93% of `screencap -h` user CPU is in `linker64`** (3 saved runs), and 63% is in the symbol lookup alone (1 run) [M].
   - On the A04, `screencap -h` is **497 ms, of which 374 ms is user CPU** (power saving off). Power mode is not the cause [M].
   - The A04 links the same closure: dlopen of libjnigraphics maps **262 .so in 395–466 ms**, against 257 in 35 ms on the
     emulator. The CPUs ran at their maximum clocks (2.3/1.8 GHz) with `low_power=0` [M] (`bench/results/screen-ui/20261221-213847-a04-resident/closure.txt`).
2. **Fix: a resident `app_process` capturer.** It asks SurfaceFlinger for a display capture (the same request `screencap` makes),
   locks the returned buffer on the CPU, and pipes the pixels to `png-fast`.
   - **On the A04 (SDK 34, USB) it is pixel-identical** in every control-valid round. Inside an open session it takes
     **171 ms against stock's 1378 ms on home (8.08×)** and **86.6 against 898 ms on Settings (10.3×)**, with drift
     1.00×/1.01× (§4b) [M]. **The kill test passes.**
   - On the emulator it is also pixel-identical (§4) [M].
   - Inside an open session it is **9.0× faster than stock on home (62.7 vs 566 ms) and 4.36× on Settings**, and
     1.86× / 2.58× faster than the `screencap | png-fast` route, with drift 1.00× (§4; emulator numbers, not USB) [M].
   - It holds no UiAutomation slot.
   - It lands as verbs plus a Java class in #73's shared UI helper (§6).
3. **The ±1 mystery is solved.** The `UiAutomation.takeScreenshot` diffs come from the **route**: WindowManager turns
   `captureDisplay` into a *layer* capture of the display root. They do not come from the GPU readback. Through the
   SurfaceFlinger display-capture route, CPU and GPU readback both give identical pixels on the emulator [M].
   On the A04, both routes and both readbacks matched stock on home and Settings [M], so the WM difference depends on the content and the device.

## 1. Baseline (approach #1): `shell -T 'screencap | png-fast'`

Recorded by worker-1 on the A04, power saving off: `bench/results/screen-ui/20261221-211822-a04-nopowersave/`, interleaved
rounds, with a same-session stock drift check at 1.01× [M].

| scene | stock `exec-out screencap -p` | `shell -T 'screencap \| rawenc png-fast'` | ratio | exact |
|---|---|---|---|---|
| home | 1385 ms | 742 ms | **1.89×** | pixel-identical |
| Settings | 882 ms | 644 ms | **1.36×** | pixel-identical |

How the A04 splits a home shot, on the device (`home/device-split.txt`, load1 10.6–35.7 for that block, so indicative):
- raw `screencap`: 594 ms;
- `screencap | png-fast`: 681 ms;
- png-fast on a frozen frame: 84 ms wall (encode 21–26 ms, output 1.53 MB).

Spawn cost (`spawn-cost.txt`, n=10, load1 6.7–7.1) [M]:

| command | real | user | sys |
|---|---|---|---|
| `toybox true` | 21 ms | 9 | 12 |
| `sh -c :` | 17 ms | 6 | 9 |
| `wm size` (binder tool, `cmd`) | 46 ms | 17 | 28 |
| `screencap -h` (prints usage, captures nothing) | **497 ms** | **374** | 114 |
| raw `screencap` | 573 ms | 395 | 152 |

So the A04 spends **~85% of a raw capture before the capture starts**. The capture itself is ~75 ms.
Earlier, with the phone possibly in power-saving mode, `screencap -h` took 528 ms
(`20261221-205202-a04/device-split.txt`). Switching power saving off removed only ~6%.

## 2. Why a no-op `screencap -h` is expensive

**What runs before `getopt`** [C]:
- `main` first calls `SurfaceComposerClient::getPhysicalDisplayIds()`, a binder call to SurfaceFlinger.
- Only then does it parse options; `-h` prints `usage()` with the first display id and returns 1
  (`frameworks/base/cmds/screencap/screencap.cpp:275-328`, android-17.0.0_r2).
- These citations are android-17. The A04 runs Android 14, whose `screencap` source is not in our checkout. That it links
  the same libraries is [E], and lease item 1 checks it.
- Before `main`, the dynamic linker loads and relocates every `DT_NEEDED` library and runs all their constructors.
  The binary declares `libbinder libcutils libgui libhwui libjnigraphics_preapex libui libutils`
  (`frameworks/base/cmds/screencap/Android.bp:20-28`, same tag). It needs `libhwui`/`libjnigraphics` only for the PNG/JPEG
  encode (`ABitmap_compressWithGainmap`, `screencap.cpp:229`). The raw branch never touches them.

**Measured on the emulator** (`bench/results/screen-ui/20261221-212232-emu-spawn/`, AVD Pixel_10_b, API 37, M2 Pro host) [M]:

| command | on-device wall, median of 10 | notes |
|---|---|---|
| `toybox true` | 9.4 ms | |
| `sh -c :` | 5.6 ms | |
| `wm size` (`cmd` → binder) | 10.6 ms | small closure |
| `screencap -h` | **41.4 ms** | user 16–21 + sys 12–23 ms ≈ real: CPU-bound, as on the A04 |
| raw `screencap` | 67.8 ms | so the capture is ~26 ms |
| `libload libbinder libui libgui` (dlopen only) | 9.4 ms | 49 mapped .so; dlopen 4.4 ms |
| `libload libhwui` | 32.1 ms | 204 mapped .so; dlopen 27.7 ms |
| `libload libjnigraphics` | 42.5 ms | 257 mapped .so; dlopen 35.0 ms ≈ `screencap -h` |

The host load for this block was 7.8 at the start and 8.7 at the end, so **this table is indicative only** (it crossed the
load-8 rule). The device load stayed under 1.5. The mapped-`.so` counts and dlopen ms come from one more single-shot run
(`libload-closure.txt`), with no load recorded.

- **Linker trace** (`LD_DEBUG=all screencap -h`, `lddebug-summary.txt`):
  - 259 shared objects, among them `libstagefright`, `libcodec2*`, `libaudioclient`, camera, DRM and power HALs, ICU, `libpdfium`, `libjxl`;
  - 98.9k `ABSOLUTE`, 44.1k `JMP_SLOT` and 8.7k `GLOB_DAT` relocations;
  - 5.08M symbol-search steps, because lookups walk the global group in load order;
  - 952 constructor calls.
- **Profile** (`simpleperf record -e cpu-clock:u -- screencap -h` ×3, `simpleperf-screencap-h.txt`):
  - `linker64` takes **90–93%** of the user samples, and `soinfo_do_lookup_impl` alone 63%;
  - the remainder is static constructors (`libjxl` ~1.7%, `libcrypto` ~1.2%).
  - Kernel samples are blocked for shell (`perf_harden`), so sys time is not profiled. The 4.4k minor faults against 480 for
    `toybox true` point to page-ins of the mapped libraries [E].
- **libgui alone is cheap.** Raw capture needs only `libgui`/`libui`/`libbinder`, and their closure costs 4.4 ms against 35 ms [M].
  The libraries a raw capture never uses cost ~85% of the link.
- **Linker section.** A binary in `/data/local/tmp` links under the `unrestricted` section of `/linkerconfig/ld.config.txt`,
  while `/system/bin/screencap` uses `system` (`LD_DEBUG`, `env.txt`). System libraries dlopen fine from `/data/local/tmp` on API 37 [M].

**A04 vs emulator** [M] (`bench/results/screen-ui/20261221-213847-a04-resident/closure.txt`, 3 reps on the device; host load1 was 9.8–10.2, but every time here is
measured on the device, which the host barely touches).

| | emulator | A04 | ratio |
|---|---|---|---|
| `libload libjnigraphics` (dlopen; mapped .so) | 35 ms; 257 | **395–466 ms; 262** | ~12× |
| `libload libhwui` | 28 ms; 204 | 374–380 ms; 215 | ~13× |
| `libload libbinder libui libgui` | 4.4 ms (dlopen); 49 | 36 ms (process total; 16 ms for libgui); 53 | |
| `toybox time -v screencap -h` | 33–40 ms, 4.4k minor faults | 445–514 ms (user 322–405), 12.5k minor faults | ~12× |

- **Same closure, slower cores.** The phone loads 262 objects against 257, while each step costs ~12×.
- **Not throttled.** All 8 CPUs were online. cpu0–3 ran at 2.14–2.30 of 2.30 GHz, cpu4–7 idled at 0.4 with a 1.8 GHz max, and `low_power=0`.
- **Conclusion:** the A04's ~500 ms start is the dynamic link of the hwui/jnigraphics closure, plus constructors and page
  faults, on slow cores [M for the link time; the share of constructors is not separated].

## 3. Approaches

Each approach answers four questions:
- **Start?** Does it remove the start cost?
- **Exact?** Does it pass `pixcmp` (exact pixels)?
- **Shell?** Does it run as the shell uid with no settings change?
- **34/emu?** Does it work on SDK 34 and the emulator?

| # | approach (angle) | start removed? | exact? | shell uid, no settings? | SDK 34 / emulator | verdict |
|---|---|---|---|---|---|---|
| 1 | **Baseline** `shell -T 'screencap \| png-fast'` (tooling + protocol) | no | **yes** [M, A04 + emu] | yes | yes [M] / yes [M] | ship now as the floor (1.36–1.89× A04) |
| 2 | **Resident `app_process` + SurfaceFlinger display capture + CPU lock + png-fast** (device process model + framework) | **yes, once per session** | **yes** [M emu + A04, both scenes] | yes; hidden API under `app_process` | emulator [M]; **SDK 34 A04 [M]** (display token from `SurfaceControl.getPhysicalDisplayToken`) | **winner: 8.08× home, 10.3× Settings on the A04** |
| 3 | Resident native capturer: `dlopen("libgui.so")` + `ScreenshotClient::captureDisplay` from `/data/local/tmp` (process model, native) | yes | same SF request as `screencap` [E] | yes; dlopen works [M API 37] | per-release C++ ABI (`gui::CaptureArgs` is generated, unstable AIDL) | reject: one build per SDK, crashes on mismatch |
| 3b | Slim native one-shot linking libgui only (no hwui) | **~85% of link** (4.4 vs 35 ms emu) | [E] same request | yes | same ABI problem as 3 | reject unless resident is impossible |
| 4 | Speak `ISurfaceComposer` over `libbinder_ndk` and read the buffer with `AHardwareBuffer_readFromParcel` (NDK, API 34+) | yes (resident) or mostly (tiny closure) | [E] same request | yes | Parcel layout of `CaptureArgs` changes between releases [E] | keep as a fallback if `app_process` is unavailable; not probed |
| 5 | WindowManager / UiAutomation route (`IWindowManager.captureDisplay`) | yes (resident) | **no** on emulator home: 1,178,752 px differ, max 42 [M]; identical on the A04 [M] | yes | yes | reject for exact: it depends on the device; also UiAutomation is exclusive (#73) |
| 6 | Pre-started or speculative capture: spawn `screencap` early, or capture after each action, or overlap with host setup | hides it at best | stale frame unless the screen is static | yes | yes | reject: `screencap` captures at start with no gate on stdin, so a pre-spawned one returns an old frame; overlap saves only the host's channel open |
| 7 | Mirror virtual display into an `ImageReader` (scrcpy-style, always a frame ready) | yes, and no capture wait | unknown: recomposited into another display [E] | yes (scrcpy does this as shell [C, scrcpy `doc/develop.md`]) | yes [E] | later: costs GPU/battery while open, exactness unproven |
| 8 | Lossy stream (MediaCodec, screen-ui.md E) | yes | **no** (lossy) | yes | device-dependent encoders | opt-in only (ADR-0004) |
| 9 | Device power mode as the cause | — | — | — | — | **ruled out**: 528 → 497 ms with power saving off, ~6% [M A04] |
| 10 | Make the system link cheaper (lazy binding, prelink, `LD_BIND_NOW` off) | — | — | needs a rebuilt `/system/bin/screencap` | — | reject: bionic has no lazy binding and no prelink (since Android 5) [E]; not ours to change |
| 11 | Fork server: keep the closure linked in a resident process and `fork()` per shot | yes | yes if the child runs our capture code | yes | yes | collapses into 2 or 3: the child cannot run `screencap`'s `main`, because bionic does not `dlopen` executables [E] |

## 4. Probes (emulator, same session as stock)

Probe code is in `bench/probes/screen-ui/spawn/`:
- `ShotSrv.java` is the resident capturer, run as `ShotSrv once|serve <route> <readback>`:
  - route `sf`: SurfaceFlinger display capture with the physical display token;
  - route `wm`: `IWindowManager.captureDisplay`;
  - readback `cpu`: `AHardwareBuffer_lock`;
  - readback `gpu`: `Bitmap.copy`.
- `shotjni.c` does the CPU lock and copy.
- `libload.c` is a dlopen-only link pricer.
- `split-dev.sh` times commands on the device.
- `exact.sh` is the oracle.
- `ab_resident.py` runs the interleaved A/B with a resident session.
- `rawenc --loop` encodes a raw frame stream as length-prefixed PNGs.

Results: `bench/results/screen-ui/20261221-212232-emu-spawn/`.

**Oracle validated first** (`exact-home/exact.tsv`, `exact-settings/exact.tsv`). Each candidate shot is bracketed by stock
`screencap` before and after, and counts only when those two are identical: that is the stock/stock control. The negative
control flips one bit of one byte in a copy, and `pixcmp` reports `diff_pixels=1, max_channel_diff=1`, so ±1 is visible to the oracle.

| route / readback | home (gradient wallpaper), valid reps | Settings |
|---|---|---|
| `sf` / `cpu` | **identical** (2 of 2 valid reps; 1 rep void: the screen moved) | **identical** 2/2 |
| `sf` / `gpu` | **identical** 2/2 valid | identical 2/2 |
| `wm` / `cpu` | **1,178,752 px differ, max 42** (every valid rep) | identical 2/2 |
| `wm` / `gpu` | same 1,178,752 px, max 42 | identical 2/2 |
| `wm-cpu` vs `wm-gpu`, `sf-cpu` vs `sf-gpu` | **identical**: the readback adds nothing | identical |

**Why WM differs** [C].
- `WindowManagerService.captureDisplay` (`services/core/java/com/android/server/wm/WindowManagerService.java:11449`,
  android-17.0.0_r2) calls `getCaptureArgs` (`:11662-11690`), which builds a **`LayerCaptureArgs` on the display's
  SurfaceControl**: a layer capture.
- `screencap` asks for a **display** capture (`screencap_utils.cpp` → `ScreenshotClient::captureDisplay`).
- Which colour step differs between the two SurfaceFlinger paths (display colour transform or dataspace) is [E]. It is visible
  only on gradients, which matches screen-ui.md's ±1 finding for `UiAutomation.takeScreenshot()`.

**Timing** (`ab-home/`, `ab-settings/`): 12 rotated rounds after 1 warmup. Each round waited for host load1 < 8, and load1 is
recorded per round in `ab.tsv`. The resident time is host wall from request to last reply byte **inside an open session**;
the one-time session start is reported on its own line.

| candidate | home ms | × stock | Settings ms | × stock | `pixcmp` vs same-round stock PNG |
|---|---|---|---|---|---|
| stock `exec-out screencap -p` | 566.0 | 1.00 | 152.4 | 1.00 | — |
| #1 `shell -T 'screencap \| rawenc png-fast'` | 116.4 | 4.87 | 89.2 | 1.72 | identical 12/12 |
| Java one-shot `ShotSrv once sf cpu \| png-fast` | 183.0 | 3.11 | 156.9 | 0.96 | identical 12/12 |
| **#2 resident `ShotSrv serve sf cpu \| rawenc --loop`, in session** | **62.7** | **9.00** | **34.6** | **4.36** | **identical 12/12** |
| stock again (drift check) | 562.8 | 1.00 | 151.4 | 1.00 | identical 12/12 |

- Load1 per round: home 5.9–7.3, Settings 5.6–6.1, all < 8.
- One-time session start, including the first shot: 198 ms (home) / 160 ms (Settings).
- **Resident against #1:** 1.86× on home and 2.58× on Settings.
  - The gap is not only `screencap`'s ~40 ms start. Each one-shot candidate also pays a new host `adb` client and a new shell
    channel, while the resident session reuses one. A bare `adb shell -T :` costs 18.7 ms on the host (`control-adb-shell-noop.txt`, n=10) [M]. So about 19 ms of the gap is
    host/channel setup, and the rest (~35 ms home, ~36 ms Settings) is the device start and the capture's own overhead.
  - On the A04 the device start is ~500 ms, so the gain there should be larger [E].

- **Device-side split of the resident shot** (`resident-split-home.txt`, `resident-split-settings.txt`, the helper's own
  stderr timings) [M]:
  - SurfaceFlinger capture: 14–16 ms steady on home and 7–8 ms on Settings (the first shots of a session: 28–82 ms);
  - CPU lock and copy: 1.3–3 ms;
  - pipe write of 10.5 MB to the encoder: 19–21 ms;
  - png-fast: 22–26 ms on home (1.88 MB) and 2.5–2.8 ms on Settings (425 KB).
  The pipe copy would go away if the encoder ran in the same process (JNI) [E].
- **Java one-shot** (`ShotSrv once sf cpu`, no resident process): 155 ms median on the device (`split.txt`) against raw
  `screencap` at 68 ms, and 183 ms end to end against #1's 116 ms on home [M]. The cold JVM, plus `services.jar` and `libandroid_servers` for the display token, cost more than
  `screencap`'s link on this host, so **a non-resident Java route is not a win**. Only the resident one is.
- **Per-CLI-call cost** (a fresh `adb2 screenshot` process attaching to the resident helper): channel connect ≈ 3.8 ms on the
  emulator (`docs/research/agent-cold-start.md`) plus the in-session time above [E].

**USB projection for the A04, home** [E], built from the A04 [M] parts in §1:
- SurfaceFlinger capture: ~75–95 ms (raw `screencap` minus `screencap -h`);
- png-fast: 21–26 ms;
- transfer of 1.53 MB plus the round trip: ~60 ms (742 − 681 ms);
- total **≈ 160–190 ms against 1385 ms stock, ≈ 7–9×**.

Settings is smaller, so ≈ 6× [E]. **Measured afterwards (§4b): 8.08× home, 10.3× Settings.**

## 4b. A04 results (SDK 34, USB 2.0, lease on server 5146)

Results are in `bench/results/screen-ui/20261221-213847-a04-resident/`.

**Route on SDK 34.** The `DisplayControl` token path (from `services.jar`) **fails** on this Samsung build:
`UnsatisfiedLinkError: library "libadb_pairing_server.so" not found: needed by libandroid_servers.so in namespace
clns-shared-2`, and the process ends with rc=137. That was seen in logcat during the first smoke test and is not saved.
`ShotSrv methods` showed that this build still has `SurfaceControl.getPhysicalDisplayIds()`/`getPhysicalDisplayToken(long)`
(`methods-sdk34.txt`). With that path tried first, all four route/readback pairs ran with rc=0 (`smoke-shotsrv.txt`) [M].
The probe now tries, in order: `getInternalDisplayToken`, `SurfaceControl.getPhysicalDisplayToken`, an `ISurfaceComposer`
Java stub (absent on this device), then `DisplayControl`.

**Exactness** (`exact-home/`, `exact-settings/`, 3 reps each) [M]:
- `sf-cpu` matched stock in **6/6 reps**, and so did `sf-gpu`.
- `wm-*` matched in every valid rep. One Settings rep is void, because the stock bracket moved.
- Readback-only comparisons were identical.
- The negative control gave `diff_pixels=1`.
- No demo mode was used: the stock before/after bracket stands in for it.

**Timing** (10 rotated rounds after 1 warmup; load1 per round 5.7–7.8 on home and 5.3–7.5 on Settings, all < 8) [M]:

| candidate | home ms | × stock | Settings ms | × stock |
|---|---|---|---|---|
| stock `exec-out screencap -p` | 1377.8 | 1.00 | 897.9 | 1.00 |
| #1 `shell -T 'screencap \| png-fast'` | 746.4 | 1.84 | 653.0 | 1.38 |
| Java one-shot (`ShotSrv once`) | 1166.6 | 1.19 | 1118.2 | 0.80 |
| **#2 resident, in session** | **171.2** | **8.08** | **86.6** | **10.34** |
| stock again (drift check) | 1368.7 | 1.00 | 888.9 | 1.01 |

- **Pixel checks** against the same round's stock PNG (`ab-*/pixcmp.tsv`):
  - Settings: every candidate identical in 10/10 rounds.
  - Home: identical in 9/10 rounds. In the remaining round the resident shot **and the stock drift control** both differ from
    that round's first stock PNG by the same 945 px, so the screen changed in that round. Every other candidate there matched.
- **Cold session start, including the first shot:** 1187 ms on home and 1105 ms on Settings.
  - **Break-even against #1 is the 2nd shot** [M arithmetic]: home 1187 + 171 = 1358 ms against 2 × 746 = 1492 ms, and
    Settings 1105 + 87 = 1192 ms against 2 × 653 = 1306 ms.
  - A single shot with no live helper should stay on #1.
- **Device-side split, steady state** (`resident-split-*.txt`):

  | part | home | Settings |
  |---|---|---|
  | SurfaceFlinger capture | 24–26 ms | 21–22 ms |
  | CPU lock + copy | 7.5–8 ms | 7.3–8.5 ms |
  | pipe of 4.6 MB to the encoder | 15–27 ms | 18–23 ms |
  | png-fast | **90–110 ms**, 1.53 MB | 23–28 ms, 195 KB |

  - The home encode is 4× slower than the same encoder on a frozen frame (21–26 ms, `20261221-211822-a04-nopowersave`).
  - Running beside the JVM, the encoder may be scheduled on the 1.8 GHz cores [E]. CPU pinning, or an in-process JNI encode,
    is the next lever for home.
- **Java one-shot is slower than #1 on the phone.** A cold JVM (~1.1 s) costs more than `screencap`'s link. Only the
  resident form wins.

## 5. A04 lease: read-only commands (run 2026-12-21, results in §4b)

Push once: `spawn/out/libload`, `spawn/out/shotsrv.jar`, `spawn/out/libshotjni.so`, and `rawenc` (aarch64) to `/data/local/tmp`
(`spawn/build.sh` builds the first three). Then, with `ANDROID_ADB_SERVER_PORT=5146` and `-s <A04>`:

1. **Closure and link split:**
   - `adb shell 'cd /data/local/tmp; for i in 1 2 3; do ./libload libbinder.so libui.so libgui.so; ./libload libhwui.so; ./libload libjnigraphics.so; done'`
   - Prints dlopen ms and the count of mapped `.so` files.
   - A count near 257 with ~12× the emulator's ms means the same closure on a slower CPU. A much larger count means One UI adds libraries.
2. **CPU state** (power-mode check without changing it):
   - `adb shell 'cat /sys/devices/system/cpu/online; for c in /sys/devices/system/cpu/cpu[0-9]*; do echo $c $(cat $c/cpufreq/scaling_cur_freq $c/cpufreq/scaling_max_freq $c/cpufreq/cpuinfo_max_freq 2>/dev/null); done; settings get global low_power; toybox time -v screencap -h 2>&1 >/dev/null | grep -E "Real|User|System|Max RSS|Minor"'`
3. **SDK 34 route smoke test, with stderr visible** (the API 34–36 branch of `ShotSrv` has never run):
   - `adb shell 'cd /data/local/tmp; CLASSPATH=/data/local/tmp/shotsrv.jar app_process /system/bin ShotSrv once sf cpu >/dev/null; echo rc=$?'`
   - Expect an `init_ms=…` line, a `capture_ms=…` line and rc=0. On a failure the stack trace says which reflective step broke.
   - **No `simpleperf` and no `LD_DEBUG` on the phone.** simpleperf may set `security.perf_harden` itself when perf is blocked
     [E], which would be a settings change on a borrowed phone. The `LD_DEBUG=<options>` env var is newer than SDK 34's linker [E].
4. **Kill test 1, the winner on SDK 34** (exactness first):
   - `ANDROID_ADB_SERVER_PORT=5146 bench/probes/screen-ui/spawn/exact.sh <A04> <results>/exact 3` on home and on Settings.
   - Then `ab_resident.py <A04> <results>/ab 10 1`.
   - **Pass:** `sf-cpu` identical in every valid rep, and resident ≥ 2× stock on both scenes with drift ≤ 15%.
   - `exact.sh` deletes its frames on the device and on the host, even on failure (exit trap). Results hold only `pixcmp`
     JSON and ShotSrv's stderr.
   - `ab_resident.py` keeps nothing on the host either: it deletes its PNGs at the end.
5. **Cleanup:** `adb shell 'rm -f /data/local/tmp/libload /data/local/tmp/shotsrv.jar /data/local/tmp/libshotjni.so /data/local/tmp/shotsrv.err /data/local/tmp/rawenc-loop.err'`.
   Keep `rawenc` only if worker-1's runs still need it.

## 5b. Kill tests (in order); 1–2 passed on the A04 (§4b), 3–4 below

1. **SDK 34 exactness and route availability (A04).**
   - `ShotSrv once sf cpu` must run: the class `android.window.ScreenCapture` and `DisplayControl` loaded from `services.jar`
     are [E] on SDK 34.
   - `exact.sh` must show `sf-cpu` identical on home and Settings.
   - If `sf` fails to load on 34, try the display token from `SurfaceControl.getInternalDisplayToken` or
     `ISurfaceComposer.getPhysicalDisplayToken` before giving up.
2. **Speed on USB.** The resident session must be ≥ 2× stock on home and Settings (the projection says 6–9×).
   Otherwise profile the parts: capture, pipe, encode, transfer.
   - **Break-even:** also record the cold session start that `ab_resident.py` prints (emulator: 160–198 ms including the first shot in the timed runs, and 542 ms in a short re-run with host load near 7.6;
     `resident-split-home-ab.txt`).
   - A resident session pays off from the second shot only if `start + n × resident < n × #1`.
   - A one-off `adb2 screenshot` with no live helper takes route #1. The helper is started for sessions and loops, or kept
     alive by #73's TTL.
3. **Coexistence.** With the resident capturer open, stock `screencap` and stock `uiautomator dump` must still work. It holds
   no UiAutomation; check this anyway.
4. **GPU readback on real hardware.** `sf-gpu` was identical on the A04 too [M], but it costs 392–588 ms on the first shot
   (`smoke-shotsrv.txt`, against 13 ms for the CPU lock). Keep the JNI CPU lock for speed.

## 6. Recommendation

| rank | approach | measured | next |
|---|---|---|---|
| 1 | **#2 resident SurfaceFlinger capture + CPU lock + png-fast** | **A04: exact, in session 8.08× home / 10.3× Settings vs stock** (4.4× / 7.5× vs #1); emulator 9.0× / 4.36× [M]; cold start ~1.1 s on the A04 | land in #73's helper; kill test 3 (coexistence); encoder pinning |
| 2 | #1 baseline `screencap \| png-fast` | A04 1.84–1.89× / 1.36–1.38×, exact [M] | keep as the one-shot route when no helper is alive (break-even at the 2nd shot) |
| 3 | #4 NDK binder route | — | only if `app_process` is unavailable |
| 4 | #7 mirror into `ImageReader` | — | for watch/stream modes, after an exactness check |
| — | 3, 3b, 5, 6, 8–11 | | rejected for the exact default (reasons in §3) |

**Where it lands.** Following the seam the lead settled, the resident capture becomes verbs plus a Java class in #73's
shared UI helper:
- `android/ui-helper` on branch `feat/ui-helper`, PR #167;
- `adb2_core::agent::ui_helper`;
- `adb2_proto::ui`.

It reuses the helper's process, channel, TTL and auth, and it must not use UiAutomation. The CPU lock needs a small JNI
library (`shotjni.c`, ~30 lines, `libandroid`/`libnativewindow` NDK APIs) shipped next to the jar. The encode should move
into the same process, as a JNI call to the `png-fast` encoder or a pipe to `adb2-agent`, to drop the 10 MB pipe copy.
Until #167 merges, nothing lands in `crates/`; the probe stays in `bench/probes/screen-ui/spawn/`.

## 7. Open

- Resident numbers exist for the emulator and the A04 (USB). There is no second phone yet.
- The display-token path differs per build: Samsung SDK 34 still has `SurfaceControl.getPhysicalDisplayToken`, and AOSP
  34+ moves it to `DisplayControl`, which this Samsung cannot load from `app_process`. Probe both on each new device family.
- Settings change on the emulator: SystemUI demo mode (`settings put global sysui_demo_allowed 1` plus demo broadcasts),
  which froze the status bar for pixel comparisons. It was made only on this private `-read-only` AVD, and nothing was
  changed on the phone.
- Why WM's layer capture differs from display capture on gradients: the colour step is not identified [E]. It does not
  matter for the recommendation, which avoids that route.
- The A04's 12× is not yet proven to be the same link on a slower CPU (§5 items 1–3).
