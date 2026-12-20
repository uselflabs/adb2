# Screen and UI: fastest correct screenshots and UI dumps (research, 2026-12-21)

Refs #43. Legend as in `docs/PLAN.md`: [M] measured (saved run cited), [C] cited (source given), [E] estimate.
Every [M] here is on **emulator TCP** (AVD Pixel_10_b, Android 17 / API 37, 1080×2424, swiftshader). It comes from
interleaved A/B rounds against stock adb 37.0.0 in the same session, each round started only at load1 < 5 (actual 3.9–5.8).
There are no USB numbers yet (§6).

**Question.** Stock `exec-out screencap -p` (595 ms emulator / 1652 ms USB [M], PLAN §1) and `uiautomator dump`
(2104–2723 ms [M]) are the slowest operations an agent repeats every step. What is the fastest way to get the
*same* pixels and the *same* UI tree?

**Answer.**

- **UI dump.** `uiautomator dump` pays a JVM start, a fresh UiAutomation registration and a fixed 1 s idle wait on every call.
  The dump itself costs 2–4 ms. A resident `app_process` helper (pushed jar, no APK, no root) that keeps one UiAutomation
  connection returns a **`cmp`-identical** dump in **3.3–10 ms** end to end, against **1996–2085 ms** stock: **~600×** [M].
- **Screenshot.** The cost is the quality-100 PNG encoder in `screencap -p`, so it depends on content. Flat Settings: 163 ms.
  Home screen over a photo wallpaper: 566 ms. Replacing only the encoder (`screencap | fast lossless encoder`, one shot, no
  resident process) gives **pixel-identical** output at **3.0–3.2×** on home and 1.4–1.6× on Settings [M].
- **Not as fast as hoped:**
  - The resident helper's own `takeScreenshot()` path is **not** pixel-identical to `screencap` on the wallpaper. 48% of pixels
    differ, mostly by ±1 and at most 40. So a warm screenshot is "visual" grade until it uses the same capture path as `screencap` (§2 A, issue).
  - Raw RGBA transfer is slower than stock on flat screens: 10 MB through the adb server costs more than the encode it saves.
- **Risk.** UiAutomation is exclusive system-wide. While our helper holds it, stock `uiautomator dump` is **killed (rc=137)** [M].
  The helper must therefore own the `uiautomator dump` route while it lives, and release the slot on TTL or request.

## 1. Where the time goes

### UI dump (stock ≈ 2 s)

| Step | Source [C] | Cost [M] |
|---|---|---|
| `app_process` + JVM + `uiautomator.jar`, then `new UiAutomationShellWrapper().connect()`: a HandlerThread, `new UiAutomation(looper, new UiAutomationConnection())`, and registering a UiTestAutomationService | `cmds/uiautomator/cmds/uiautomator/src/.../DumpCommand.java` `run()`; `cmds/uiautomator/library/testrunner-src/.../UiAutomationShellWrapper.java:24-35` (android-17.0.0_r2) | cold helper, no idle wait, end to end: **169 ms** Settings / 209 ms home |
| `uiAutomation.waitForIdle(1000, 1000 * 10)`: returns once no accessibility event has arrived for 1000 ms | `DumpCommand.java` | cold helper with the same 1000 ms wait: **1189 / 1300 ms** |
| Tree walk + XML (`AccessibilityNodeInfoDumper.dumpWindowToFile`) | same | **2.1–2.3 ms** on device (warm) |
| Stock `exec-out uiautomator dump /dev/tty` | | **1996 ms** Settings / **2085 ms** home |

Stock minus cold-helper-with-idle-1000 leaves ~0.8 s that the probe did not attribute. It is probably process
teardown, because the probe ends with `System.exit` [E]. `uiautomator dump --compressed` is no faster (1969 / 2100 ms),
because the idle wait dominates.

### Screenshot

| Step | Source [C] | Settings [M] | Home [M] |
|---|---|---|---|
| `screencap` spawn + SurfaceFlinger capture, raw out | `cmds/screencap/screencap.cpp` `main`, `saveImage` raw branch: 16-byte header (w,h,format,dataspace) then the rows | 50 ms device wall | 50 ms |
| + PNG encode, quality 100 (`ABitmap_compressWithGainmap`) | `screencap.cpp` `saveImage` | `-p` 130 ms device wall | **510 ms** (480 ms user CPU) |
| PNG size | | 216 KB | 1.34 MB |
| Stock end to end | | **162.8 ms** | **566.4 ms** (drift check 560.5, 1.01×) |

On the home scene, 90% of stock's time is PNG encoding on one device core. That matches the PLAN baseline (595 ms, home screen).

## 2. Approaches

### A. Warm UiAutomation in a resident `app_process` helper (device process model + Android framework)

**Mechanism.** `CLASSPATH=<adb2-ui.jar>:/system/framework/uiautomator.jar app_process /system/bin Adb2Ui serve` runs as shell.
It connects once through the platform's own `UiAutomationShellWrapper` and serves `dump [idleMs]` / `shot <fmt>` on one channel.
Dumps go through the same `AccessibilityNodeInfoDumper.dumpWindowToFile`, so the XML is stock-format by construction.
The jar is ~5 KB, built with d8 (`bench/probes/screen-ui/java/`).

**Why `dump 1000` is still ~5 ms.** `waitForIdle` returns once the last accessibility event is older than the timeout. A
resident connection has been receiving events all along, so on a quiet screen the condition already holds. Stock has the
same "idle for 1 s" semantics but pays the full second, because it connects fresh.

**Measured** [M] (`20261221-013830` Settings, `20261221-014901` home; host round trip over `adb shell -T`, median of 20):

| request | Settings | Home | equals stock? |
|---|---|---|---|
| `dump 0` | **3.3 ms** (device 2.1) | **3.4 ms** (device 2.3); re-run `20261221-015426`, n=5: 10.2 ms | `cmp`-identical (29 KB / 34 KB) |
| `dump 100` | 2.9 | 3.9 | identical |
| `dump 1000` (stock's idle rule) | 5.5 | 5.7 | identical |
| first reply incl. JVM + connect | 145 | 175 | |
| `shot pngfast` (Java, zlib-1, Up filter) | 34.6 | 123.4 | Settings identical; **home: not identical** |
| `shot png` (`Bitmap.compress`) | 81.5 | 530.5 | same as pngfast |
| `shot jpeg80` | 28.4 | 63.4 | lossy |
| `shot webpll` | 74.8 | 856.6 | — |
| `shot raw` (10.5 MB) | 80.9 | 123.2 | — |

**The screenshot is not pixel-exact.** `UiAutomation.takeScreenshot()` goes through `UiAutomationConnection.takeScreenshot` →
`WindowManager.captureDisplay` (`UiAutomation.java:1259-1297`, `UiAutomationConnection.java:247-260`) [C]. That is a different
capture request from `screencap`'s `ScreenshotClient` call. On the gradient wallpaper, 1,170,825 of 2,617,920 pixels differ in R/G/B
(never in alpha), typically by ±1 and at most 40. Two stock captures 1 s apart are identical, so the screen is static [M]
(`20261221-014901/equivalence-shot-recheck.txt`). The likely cause is different dithering or colour handling in that path [E].
The fix is for the helper to issue the same capture as `screencap` (hidden `ScreenCapture`/`SurfaceControl` capture-display API via
reflection, as scrcpy does for its display capture) and verify it with `pixcmp`. Until that passes, warm shots are labelled `"exact": false`.

**Gain.** UI dump: **~600×** [M]. On USB [E] the dump is 30–35 KB, so about 1 ms of transfer plus one channel round trip
(2–4 ms, `docs/research/call-latency.md`) gives ≈ 5–10 ms against ~2.1–2.5 s.

**Risks.**
- **Exclusive slot.** `UiAutomationManager.java:127-130` throws "already registered!" [C]. With our helper alive, stock
  `uiautomator dump` died with rc=137 [M] (`coexist.txt`). Appium/UIAutomator2 and instrumentation tests would collide the same way [E].
  Mitigations:
  1. While the helper lives, adb2 routes `uiautomator dump` (plain passthrough too) to the helper. The output is byte-identical.
  2. Idle TTL and `adb2 ui release`.
  3. If *our* connect hits "already registered", never kill the owner: fall back to stock and report `fallback_reason`.
- **Bridge not ready right after connect.** `getRootInActiveWindow()` can be null (DumpCommand's comment). Retry for ≤1 s, on the first call only.
- **Lifecycle and auth.** Reuse the resident-agent design (abstract socket + HMAC challenge + idle TTL, `docs/research/agent-cold-start.md` §1, #59).
  Java can serve an abstract socket with `android.net.LocalServerSocket` [E]. Do not invent a second protocol. A leaked helper
  blocks the next connect: seen during development, then killed.
- **Hidden API.** Only `UiAutomationShellWrapper` and `DisplayManagerGlobal` are used, both from the platform's own uiautomator path.
  Processes started by shell through `app_process` are not app processes and are not subject to the app hidden-API policy [E]. scrcpy relies
  on the same launch model (`doc/develop.md`: "adb shell CLASSPATH=… app_process / …") [C].
- **API levels.** UiAutomation from shell: API 18+ [C]. `uiautomator.jar` present on this API 37 image [M]. Check per release, with stock fallback when it is absent.

**Cost.** Medium: a ~250-line Java helper shipped inside adb2, plus the host channel. Lifecycle is shared with #59.

### B. Keep the stock capture, replace the encoder: `screencap | agent codec` (Android tooling + protocol; one shot)

**Mechanism.** Run raw `screencap` and pipe it into a native encoder on the device (`rawenc`, which becomes a mode of `adb2-agent`).
`png-fast` (fdeflate, Up filter) is still a PNG. `zstd -1`/`lz4` produce a container that the host decodes (and re-encodes to PNG when a
file is asked for). Device encode time on the same raw frame [M]: home png-fast 15.4 ms, zstd-1 19.5 ms, lz4 15.0 ms, against Skia
PNG-100's ~460 ms.

**Measured** [M], 10 interleaved rounds (`ab-shot.txt`):

| candidate | Settings ms | × stock | Home ms | × stock | bytes (home) | exact? |
|---|---|---|---|---|---|---|
| stock `screencap -p` | 162.8 | 1.00 | 566.4 | 1.00 | 1.34 MB | — |
| stock `screencap -p` (drift check) | — | — | 560.5 | 1.01 | | |
| `screencap \| rawenc png-fast` → PNG | 121.9 | **1.39** | 178.2 | **3.24** | 1.89 MB | pixel-identical |
| `screencap \| rawenc zstd1` (container) | 104.3 | **1.61** | 186.3 | **3.02** | 1.94 MB | pixel-identical |
| `screencap \| rawenc lz4` → host PNG | 117.9 | 1.38 | 253.8 | 2.26 | 3.28 MB | pixel-identical |
| `screencap \| rawenc png-fast --half` | 112.7 | 1.49 | 118.4 | 4.76 | 0.64 MB | downscaled |

"Pixel-identical" is proved in two parts:

1. **Stock = raw.** Raw `screencap` decodes to the same RGBA as an adjacent stock `screencap -p` PNG, for all 2,617,920 pixels
   (`equivalence-shot.tsv` in every run).
2. **Each codec is lossless on one frozen frame.** png-fast, lz4, zstd-1 and lz4 → host png-fast, all fed the same saved raw frame, decode back
   to it exactly (`20261221-015426/equivalence-codec.tsv`, home).

The adjacent-capture comparisons for the codecs (`equivalence-shot.tsv`) are identical on Settings. On home they are identical except for
an occasional row where the launcher changed between the two captures, with the output size differing too. `equivalence-shot-recheck.txt`
repeats all of them on a settled home screen: all identical. That is why part 2 was added.

**Ceiling.** What remains is the `screencap` spawn plus capture (~50 ms) and moving ~2 MB (home) through the adb server. On USB 2.0, 1.9 MB is ≈ 55 ms
against stock's 1.34 MB ≈ 38 ms [E]. Both sides are small next to the ~460 ms the encoder saves on a phone-class CPU. The phone's share of encode
versus transfer in its 1652 ms is not measured (§6).

**Risks.** Low: exact, no resident state, works on any API with raw `screencap`. Needs our binary on the device (adb2-agent is already deployed).
**Cost.** Small.

### C. Lossy formats the platform already has: `screencap -j`, helper JPEG (avoid the work)

`screencap.cpp` accepts `-j` (JPEG, quality 100) from android-16.0.0_r1. It is absent at 15.0.0_r1 and still missing from the usage text
at 17.0.0_r2 (getopt `"apjhd:"`) [C]. Measured: **102.5 ms (1.63×) Settings, 114.9 ms (4.94×) home**, 362 / 688 KB [M].
Helper `jpeg80`: 28 / 63 ms. Lossy: fine for a vision model, wrong for golden tests. Expose it as opt-in `--format jpeg`; the default stays lossless.

### D. Raw transfer, encode on the host (host process model + transport)

`exec-out screencap` with no `-p`: 481.5 ms (**0.33×**) on Settings and 468 ms (1.22×) on home. 10.47 MB moves at ~22 MB/s through the adb
server and emulator pipe [M]. On USB 2.0 that is ≈ 300 ms of transfer alone [E]. Rejected as a default. Use it only for in-memory RGBA consumers,
and compress it (B).

### E. Video stream: screenshot = latest decoded frame (Android framework + speculation; PLAN M5)

scrcpy encodes a display `Surface` with `MediaCodec` from a jar under `app_process`. It emits frames only on change and uses
`KEY_REPEAT_PREVIOUS_FRAME_AFTER` for static screens (scrcpy `doc/develop.md`, "Video encoding") [C]. minicap streams libjpeg-turbo JPEGs
at 30–40 fps on newer devices and suggests half resolution for maximum fps (minicap `README.md`) [C]. Gain [E]: screenshot ≈ frame age
(≤33 ms) plus a host copy. Risks: lossy video, a host decoder dependency, encoder variance across devices, and battery cost. Not a drop-in for
`screencap -p`. Cost: large. Build it only if agents need >10 shots/s.

### F. Avoid sending unchanged frames and trees (caching)

Inside the helper (or agent), hash the raw frame and the dump. If a hash equals the last one sent, reply `unchanged` plus a reference. A black frame is
detected from a subsample max. Hashing 10 MB is a few ms on arm64 [E]. This serves PLAN helper #23 (`shot --wait-frame`, black-frame flag) and M3.
The only risk is exactness: use a full-buffer hash, never a subsample, for `unchanged`. Cost: small.

### G. Cheaper partial UI facts (avoid the work)

For "which screen am I on": `dumpsys window displays | grep mCurrentFocus|mFocusedApp` takes **28–42 ms (50–71×)** [M].
`dumpsys activity top` is unreliable: 51 ms on Settings but **5064 ms on the launcher (0.41×)** [M]. Expose `adb2 ui focus --json` on the
`dumpsys window` route.

### H. Downscale on the device (transport)

`--half` (2×2 box filter before encoding) gives 4.76× on home, 1.49× on Settings [M], and 3× fewer bytes. On USB it also cuts transfer [E].
Exactness is lost by design. It is for `--max-width` users (vision models resize anyway).

## 3. Ranked recommendation

| rank | approach | expected gain | measured gain (emulator) | risk | cost |
|---|---|---|---|---|---|
| 1 | **A: resident UiAutomation helper for `ui dump` / `find`** + `uiautomator dump` routing + slot TTL/release | ~300–600× on both transports [E USB] | **3.3–10 ms vs 1996–2085 ms ≈ 200–600×**, `cmp`-identical [M] | medium (exclusive slot, mitigated; lifecycle shared with #59) | medium |
| 2 | **B: `screencap \| adb2-agent png-fast/zstd1`** as the default `screenshot` (exact) | 1.4–3.2× emulator; more on a phone CPU [E] | Settings 1.39–1.61×, home **3.02–3.24×**, pixel-identical [M] | low | small |
| 3 | A-shot: warm helper screenshot once it uses `screencap`'s capture path (exact) | 4–5× home | 123 ms vs 566 = 4.6× but **not exact yet** [M] | medium (hidden API) | small on top of A |
| 4 | C: `--format jpeg` (`-j` on API ≥ 36, or helper JPEG) | 1.6–5× one shot, ~9× warm | 1.63× / 4.94×; warm 63 ms on home [M] | lossy (opt-in) | trivial |
| 5 | G: `ui focus` from `dumpsys window` | 50–70× | 28–42 ms [M] | none | trivial |
| 6 | F: unchanged/black detection | ~∞ on static screens [E] | — | exactness | small |
| 7 | H: `--half` / `--max-width` | ~1.5–4.8× | 4.76× home [M] | not exact (by design) | trivial |
| 8 | E: MediaCodec stream (M5) | ≤33 ms frame age [E] | — | lossy, heavy | large |
| — | D: raw transfer | — | 0.33–1.22× [M], rejected | — | — |

**Build first:** #1. It is the largest measured ratio in the project, its output is byte-identical, and it unlocks
`ui find/tap/wait` (helpers #4, #21, M4, M10). Build #2 in parallel: it is small, exact and has no resident state.

**Kill tests.**
1. On the USB phone, warm `ui dump` must be ≤ 20 ms and `cmp`-identical to stock on 3 apps. If it misses: device time is 2 ms, so profile the channel.
2. With the helper alive, `adb2 exec-out uiautomator dump /dev/tty` must return stock bytes (routed), and a foreign stock `uiautomator dump` must succeed
   ≤ 1 s after `adb2 ui release`.
3. #2 on the USB phone, home scene: ≥ 2× stock `screencap -p` and pixel-identical, or it stays on the stock route (ADR-0004).

## 4. Equivalence evidence [M]

- **UI:** `equivalence-ui.tsv` in every run. The cold helper (idle 1000), the warm helper (idle 0 and 1000) and a second stock dump are `cmp`-identical to stock.
- **Screenshots:** `equivalence-shot.tsv`, plus `equivalence-shot-recheck.txt` for home. Every B/D candidate is pixel-identical to stock. The warm helper is identical on Settings, not on home (§2 A).
- **Coexistence:** `coexist.txt` in every run. Helper ok → stock `uiautomator dump` **rc=137 Killed** → helper still ok.

## 5. Probes and results

- `bench/probes/screen-ui/run.sh` (`SCENE=settings|home`). Gates: health (no stray `app_process`, stock dump works, screenshot not black)
  and settle (two identical raw frames). Status bar frozen by SystemUI demo mode. A load gate (`load1 < 5`) before every A/B round and timed stage.
- `java/Adb2Ui.java` + `build.sh`: the helper. `rawenc/` (device/host codecs, `--half`, `--in`) + `pixcmp`. `ab.py` (rotated interleaved rounds),
  `warm_client.py`, `coexist.py`.
- Results, quiet host:
  - `bench/results/screen-ui/20261221-013830` (Settings) and `20261221-014901` (home).
  - `20261221-015426` is a short home re-run (3/2/5 rounds) that checks the settle gate and holds the codec-losslessness evidence.
    Its A/B ratios agree with `014901`: zstd-1 3.14×, `-j` 5.08×, half 4.59×.
- `20261221-010320-dry` and `20261221-011500` ran at load1 13–70 and are **indicative only** (`HIGH-LOAD.md`). Their correctness results agree.

## 6. Open

- USB phone: kill tests 1–3 (coordinator). The split of encode versus transfer inside the phone's 1652 ms is unknown.
- An exact warm screenshot (capture path parity with `screencap`): rank 3, follow-up in the screenshot issue.
- The unattributed ~0.8 s inside stock `uiautomator dump`: not profiled. It does not change the ranking.
