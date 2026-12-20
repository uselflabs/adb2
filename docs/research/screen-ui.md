# Screen and UI: fastest correct screenshots and UI dumps (research, 2026-12-21)

Refs #43. Legend as in `docs/PLAN.md`: [M] measured (saved run cited), [C] cited (source given), [E] estimate.

**Setup.** Every [M] here is on **emulator TCP**: AVD Pixel_10_b, Android 17 / API 37, 1080×2424, swiftshader. Stock is adb 37.0.0.
Ratios come from interleaved, rotated A/B rounds against stock in the same session (`bench/probes/screen-ui/ab.py`), and every round
waited for load1 < 5. Some `env.txt` files say "out of the load rule": that note records load1 *at script start* (up to 8.8). The
per-round gate came after it, and each round's load1 is in `ab.tsv`.

There are no USB numbers yet (§6).

**Question.** Stock `exec-out screencap -p` (595 ms emulator / 1652 ms USB [M], PLAN §1) and `uiautomator dump`
(2104–2723 ms [M]) are the slowest operations an agent repeats every step. What is the fastest way to get the
*same* pixels and the *same* UI tree?

**Answer.**

1. **UI dump: a resident UiAutomation helper.**
   - `uiautomator dump` pays, on every call, for a JVM start, a fresh UiAutomation registration and a fixed 1 s idle wait. The tree walk itself takes 2–4 ms.
   - A resident `app_process` helper (pushed jar, no APK, no root) keeps one UiAutomation connection open. It returns a **`cmp`-identical** dump
     in **3.3–10 ms** inside an open session, against **1996–2085 ms** stock: **~200–600×** [M].
   - It stays identical across screen transitions [M]. It also answers on screens where stock **fails** ("could not get idle state") [M].
   - A **cold one-shot** helper with no idle wait is 169–219 ms (**~10×**), `cmp`-identical, with no resident process [M].
2. **Screenshot: `adb shell -T 'screencap | fast lossless encoder'`.** This one-shot path is **pixel-identical** at **4.6× on the home scene**
   (128.7 vs 649.5 ms) and **1.67× on flat Settings** (95.5 vs 155.6 ms) [M]. Two causes, both measured:
   - Stock's quality-100 PNG encode takes 90% of the time on photo-like content.
   - **Stock `exec-out` moves bulk data at ~22 MB/s, while `shell -T` (shell protocol v2) moves the same bytes 3.5× faster** [M].
     This second finding matters beyond screenshots (§2 D).
3. **Negative results.**
   - The helper's `UiAutomation.takeScreenshot()` is **not** pixel-identical to `screencap` on gradients. 45% of pixels differ, mostly by ±1 and at most 40.
   - Raw RGBA over `exec-out` is slow. The cause is the `exec:` service, not the data size and not `screencap`'s row-by-row writes [M].
4. **Risk: one UiAutomation per system.** While the helper holds it, stock `uiautomator dump` is **killed (rc=137)** [M].
   So the helper must own the `uiautomator dump` route and release the slot on TTL or on request.

## 1. Where the time goes

### UI dump (stock ≈ 2 s)

| Step | Source [C] (android-17.0.0_r2) | Cost [M] |
|---|---|---|
| `app_process` + JVM + `uiautomator.jar`, `new UiAutomationShellWrapper().connect()`: HandlerThread, `new UiAutomation(looper, new UiAutomationConnection())`, register the service | `cmds/uiautomator/cmds/uiautomator/src/.../DumpCommand.java` `run()`; `cmds/uiautomator/library/testrunner-src/.../UiAutomationShellWrapper.java:24-35` | cold helper, idle 0, end to end: **169 ms** Settings / 209–219 ms home |
| `uiAutomation.waitForIdle(1000, 1000 * 10)`: no accessibility event for 1000 ms, or fail after 10 s | `DumpCommand.java` | cold helper with the same wait: **1189 / 1255–1300 ms** |
| Tree walk + XML (`AccessibilityNodeInfoDumper.dumpWindowToFile`) | same | **2.1–2.3 ms** on device (warm) |
| Stock `exec-out uiautomator dump /dev/tty` | | **1996 ms** Settings / **2085 ms** home |

About 0.8 s of stock remains unattributed. It is probably JVM/process teardown, since the probe ends with `System.exit` [E].
`uiautomator dump --compressed` is no faster (1969 / 2100 ms) [M], because the idle wait dominates.

### Screenshot

| Step | Source [C] | Settings [M] | Home [M] |
|---|---|---|---|
| `screencap` spawn + SurfaceFlinger capture, raw | `cmds/screencap/screencap.cpp` `main` → `screencap::capture(displayId, captureArgs)`; raw branch of `saveImage`: 16-byte header (w,h,format,dataspace), then one `write()` per row | 50 ms device wall | 50 ms |
| + PNG encode, quality 100 (`ABitmap_compressWithGainmap`) | `screencap.cpp` `saveImage` | `-p`: 130 ms device wall | **510 ms** (480 ms user CPU) |
| PNG size | | 216 KB | 1.34 MB |
| Stock `exec-out screencap -p` end to end | | **155–163 ms** | **566–650 ms** (drift check 560.5 = 1.01×) |

On the home scene, 90% of stock's time goes to PNG encoding on one device core. That is in line with the PLAN baseline (595 ms, home screen).
Every screenshot claim must name its scene.

## 2. Approaches

The angles covered are: device process model and Android framework (A), Android tooling plus protocol (B), avoiding the work (C, G), protocol and
transport (D), framework streaming (E), caching (F), downscaling (H) and kernel/OS (I).

### A. Warm UiAutomation in a resident `app_process` helper (device process model + Android framework)

**Mechanism.** `CLASSPATH=<adb2-ui.jar>:/system/framework/uiautomator.jar app_process /system/bin Adb2Ui serve` runs as the shell uid.
- It connects once through the platform's own `UiAutomationShellWrapper` and serves `dump [idleMs]` / `shot <fmt>` on one channel (`adb shell -T` in the probe).
- Dumps use the same `AccessibilityNodeInfoDumper.dumpWindowToFile` as stock, so the XML is stock-format by construction.
- The jar is about 5 KB, built by d8 (`bench/probes/screen-ui/java/`).

**Why `dump 1000` is still about 5 ms.** `waitForIdle` returns once the last accessibility event is older than the timeout. A resident
connection has been receiving events all along, so on a quiet screen the condition already holds. This is the same "idle for 1 s" rule as stock.
Stock connects fresh, so it pays the full second every time.

**Measured** [M]. Runs: `20261221-013830` (Settings) and `20261221-014901` (home). Times are the host round trip inside an already-open
helper session, median of 20, measured in a separate block from the stock A/B rounds (not interleaved with stock):

| request | Settings | Home | equals stock? |
|---|---|---|---|
| `dump 0` | **3.3 ms** (device 2.1) | **3.4 ms** (device 2.3); short re-run `015426` (n=5): 10.2 ms | `cmp`-identical (29 KB / 34 KB) |
| `dump 100` | 2.9 | 3.9 | identical |
| `dump 1000` (stock's idle rule) | 5.5 | 5.7 | identical |
| first reply, including JVM + connect | 145 | 175 | |
| `shot pngfast` (Java, zlib-1, Up filter) | 34.6 | 123.4 | Settings identical; **home not identical** |
| `shot png` (`Bitmap.compress`) | 81.5 | 530.5 | same as pngfast |
| `shot jpeg80` | 28.4 | 63.4 | lossy |
| `shot webpll` | 74.8 | 856.6 | — |
| `shot raw` (10.5 MB) | 80.9 | 123.2 | — |

**Transitions** [M] (`20261221-020304-followup/transitions.tsv`). For each transition, the helper connects and dumps on the old screen, the
screen changes, and the helper dumps again. Then the helper quits, stock dumps, and the two are compared with `cmp`:

| after navigating to | helper `dump 0` | helper `dump 1000` |
|---|---|---|
| Network settings | identical | identical |
| Apps settings | identical | identical |
| Home | identical | identical |
| About device (content keeps emitting events) | 24.7 KB tree; **stock failed**: "ERROR: could not get idle state." after 10 s | times out like stock |
| cold one-shot `dump 0` (Settings) | identical | — |

A gotcha found along the way: stock `uiautomator dump` exits 0 even when it prints the error, and it leaves the *old* file in place. A recipe
like `dump && cat` silently returns a stale tree. adb2's stock route must check stderr.

**Not exact: the helper screenshot.**
- `UiAutomation.takeScreenshot()` calls `UiAutomationConnection.takeScreenshot`, which goes through `WindowManager.captureDisplay` with
  `CaptureArgs.Builder().setSourceCrop(crop)` (`UiAutomation.java:1259-1297`, `UiAutomationConnection.java:247-260`) [C].
  `screencap` calls `screencap::capture` with default `gui::CaptureArgs` [C].
- On the gradient wallpaper, 1,170,825 of 2,617,920 pixels differ in R/G/B (never in alpha), typically by ±1 and at most 40. Two stock
  captures 1 s apart were identical, so the screen was static [M] (`20261221-014901/equivalence-shot-recheck.txt`).
- Why the two capture requests give different pixels (dithering, colour handling) is unknown [E].
- The acceptance test is `pixcmp` against `screencap` on the home scene. Until it passes, warm shots are labelled `"exact": false`.

**Gain.**
- UI dump inside a session: **~200–600×** [M].
- A *new* CLI process also pays the connect to the resident helper. Using the `localabstract:` resident-agent design, that is ~3.8 ms
  ([M] in `docs/research/agent-cold-start.md`), so ≈ 7–14 ms per CLI call on the emulator [E].
- USB [E]: a 30–35 KB dump is ≈ 1 ms of transfer plus one channel round trip (2–4 ms, `docs/research/call-latency.md`), so ≈ 5–10 ms against ~2.1–2.5 s.

**Risks.**
- **Exclusive slot.** `UiAutomationManager.java:127-130` throws "already registered!" [C]. With our helper alive, stock `uiautomator dump`
  was killed with rc=137 [M] (`coexist.txt`, every run). Appium/UIAutomator2 and instrumentation tests are presumably blocked the same way [E].
  Mitigations:
  1. While the helper lives, adb2 routes `uiautomator dump` to it, including plain passthrough. The output is byte-identical.
  2. Idle TTL and `adb2 ui release`.
  3. If *our* connect hits "already registered", never kill the owner. Use the stock route and report `fallback_reason` (ADR-0003/0004).
- **Idle semantics.** `dump 0` skips the idle wait. The default stays `--idle 1000` (stock semantics, still ~5 ms warm). `--idle 0` is opt-in,
  for screens that never go idle, where stock fails.
- **Bridge not ready right after connect.** `getRootInActiveWindow()` can return null (DumpCommand's comment). Retry for ≤1 s, on the first call only.
- **Lifecycle and auth.** Reuse the resident-agent design: abstract socket, HMAC challenge, idle TTL (`docs/research/agent-cold-start.md` §1, #59).
  Java can serve an abstract socket with `android.net.LocalServerSocket` [E]. A leaked helper blocks the next connect (seen during development).
- **Hidden API, no root.** Only `UiAutomationShellWrapper` and `DisplayManagerGlobal` are used, the same classes as the platform's uiautomator.
  `app_process` started by shell is not an app process, so the app hidden-API policy does not apply [E]. scrcpy relies on the same launch model
  ("adb shell CLASSPATH=… app_process / …", scrcpy `doc/develop.md`) [C].
- **API level.** `android.app.UiAutomation`: API 18+ (developer.android.com reference, "Added in API level 18") [C].
  `uiautomator.jar` is present on this API 37 image [M]. adb2 must check for it per device and use the stock route when it is absent.

**Cost.** Medium: a ~250-line Java helper shipped inside adb2, plus the host channel. Lifecycle work is shared with #59.

### B. Keep the stock capture, replace the encoder: `shell -T 'screencap | agent codec'` (Android tooling + protocol; one shot)

**Mechanism.** Run raw `screencap` and pipe it into a native encoder on the device (`rawenc` in the probe; it would become an `adb2-agent` mode).
- `png-fast` (fdeflate, Up filter) is still a PNG.
- `zstd -1` produces a container. The host decodes it and re-encodes to PNG when a file is wanted.
- Device encode time on the same raw frame (home) [M]: png-fast 15.4 ms, zstd-1 19.5 ms, lz4 15.0 ms, against ~460 ms for Skia PNG-100.

**Measured** [M]: `20261221-020304-followup/ab-shellT.txt`, 8 rounds, plus `014901`/`013830/ab-shot.txt`, 10 rounds, for the `exec-out` variants.

| candidate | Settings ms | × stock | Home ms | × stock | exact? |
|---|---|---|---|---|---|
| stock `exec-out screencap -p` | 155.6 | 1.00 | 649.5 | 1.00 | — |
| **`shell -T 'screencap \| rawenc png-fast'` → PNG** | **95.5** | **1.67** | **128.7** | **4.61** | pixel-identical |
| `shell -T 'screencap \| rawenc zstd1'` (container) | 92.6 | 1.68 | 176.5 | 4.44 | pixel-identical |
| same, then host zstd → png-fast | 98.5 | 1.58 | 162.6 | 4.07 | pixel-identical |
| `exec-out 'screencap \| rawenc png-fast'` | 121.9 | 1.39 | 178.2 | 3.24 | pixel-identical |
| `exec-out 'screencap \| rawenc zstd1'` | 104.3 | 1.61 | 186.3 | 3.02 | pixel-identical |
| `exec-out 'screencap \| rawenc png-fast --half'` | 112.7 | 1.49 | 118.4 | 4.76 | downscaled |

**Exactness** is proved in three parts:
1. Raw `screencap` decodes to the same RGBA as an adjacent stock `screencap -p` PNG, all 2,617,920 pixels (`equivalence-shot.tsv`, every run).
2. Each codec is lossless on one frozen frame (`20261221-015426/equivalence-codec.tsv`).
3. Each end-to-end output equals an adjacent stock PNG (`ab-shellT.txt`, `equivalence-shot*.tsv`).

On home, a few adjacent comparisons differed while the output size also changed. That is consistent with the launcher redrawing between captures [E].
The settled re-check (`equivalence-shot-recheck.txt`) and the frozen-frame test are identical.

**Ceiling.** What remains is the `screencap` spawn plus capture (~50 ms), the shell round trip, and ~1.9 MB of output.
- On USB 2.0, 1.9 MB is ≈ 55 ms against stock's 1.34 MB ≈ 38 ms [E]. That is small next to the ~460 ms encode saved, but the encode share
  on a phone CPU is not yet measured (§6).
- `zstd1` sends ~1.9 MB on home and ~150 KB on Settings. Where bytes cost more (USB), zstd-3 (1.85 MB) or a tuned PNG filter may beat png-fast [E].

**Risks.**
- Low: exact, no resident state, no root. Works on any API with raw `screencap` and shell v2 (API 24+, `docs/research/adb-protocol.md`).
- Needs our binary on the device, which the existing agent deploy covers (#59 lifecycle).
- Plain mode must still write a real PNG; the zstd container is for `serve`/JSON consumers (ADR-0003).

**Cost.** Small.

### C. Lossy formats the platform already has: `screencap -j`, helper JPEG (avoid the work)

- **The flag.** `screencap.cpp` accepts `-j` (JPEG, quality 100) from android-16.0.0_r1 on [C]:
  - it is absent at 15.0.0_r1;
  - it is still missing from the usage text at 17.0.0_r2 (getopt `"apjhd:"`).
- **Measured** [M]:
  - `exec-out screencap -j`: **102.5 ms (1.63×) on Settings, 114.9 ms (4.94×) on home**, 362 / 688 KB.
  - Helper `jpeg80`: 28 / 63 ms.
- **Risks.** Lossy: fine for a vision model, wrong for pixel diffs or golden tests. `-j` needs API 36+. No root needed.
  ADR-0004: it is not "the same result", so it is never the default; it is opt-in as `--format jpeg`.
- **Cost.** Trivial.

### D. Raw transfer, and why stock `exec-out` is slow for bulk data (protocol + transport)

- **Raw over `exec-out` is slow.** `exec-out screencap` (no `-p`) moves 10.47 MB in 472–503 ms, ~22 MB/s [M].
- **Not the row-by-row writes.** Hypothesis: `screencap` raw does one `write()` per row (2,424 writes). Piping it through a single-write buffer
  changed nothing (517 ms) [M] (`20261221-020304-followup/ab-raw.txt`).
- **It is the service.** The same bytes over `adb shell -T screencap` take **133.4 ms, 3.55× faster**, with `cmp`-identical output [M]
  (`ab-raw-service.txt`).
  - `exec-out` uses the `exec:` service, a raw subprocess with no shell protocol. `shell -T` uses `shell,v2:` (`docs/research/adb-protocol.md`, Services) [C].
  - Why `exec:` is slower in adbd is not profiled. A smaller read size or a different subprocess I/O path in adbd's `exec:` handling is plausible [E].
- **Consequences.**
  1. Every bulk `exec-out` (screencap, `cat` of files, `screenrecord`) may be 3× slower than it needs to be on the emulator. adb2's
     native `exec-out` should be A/B-tested against `shell,v2` for bulk output: a cross-cutting follow-up for the call-latency and sync topics.
  2. Raw RGBA as a screenshot format is still rejected. Even over shell v2, 10.5 MB on USB 2.0 is ≈ 300 ms of transfer [E].
- **Risks.** Over shell v2, stdout must be binary-clean: `-T` (no PTY) is required [C, adb-protocol.md], and it is verified by `cmp` here [M].

### E. Video stream: screenshot = latest decoded frame (Android framework + speculation; PLAN M5)

- **Mechanism.** scrcpy runs a jar under `app_process` that encodes a display `Surface` with `MediaCodec`. It emits frames only on change and uses
  `KEY_REPEAT_PREVIOUS_FRAME_AFTER` for static screens (scrcpy `doc/develop.md`, "Video encoding") [C].
- **Prior art.** minicap streams libjpeg-turbo JPEGs from a virtual display at 30–40 fps on newer devices, and recommends half resolution for the
  highest fps (minicap `README.md`) [C].
- **`--wait-frame`.** Frame counters come for free here: the encoder's presentation timestamps say when the screen last changed [E].
- **Gain** [E]: screenshot ≈ frame age (≤33 ms at 30 fps) plus a host copy.
- **Risks.** Lossy video. Needs a host decoder (ffmpeg/VideoToolbox). Encoder support varies by device. Battery cost. No root needed.
  Not a drop-in for `screencap -p` (ADR-0004: opt-in only).
- **Cost.** Large.

### F. Avoid sending unchanged frames and trees (caching)

- **Mechanism.** The helper/agent hashes the raw frame and the dump. If a hash equals the last one sent, it replies `unchanged` plus a reference.
- **Black frames** are detected from a subsample maximum.
- **Dump diffing.** Send node-level changes against the last tree. A JSON patch of a 30 KB tree is typically small [E].
- **Compact JSON.** A dump built straight from `AccessibilityNodeInfo` (only non-default fields, integer bounds) would be ~3–5× smaller than the
  XML [E]. It matters on USB and for the agent's token budget, and plain mode keeps the stock XML (ADR-0003).
- **Gain** [E]: a few bytes on a static screen. Hashing 10 MB is a few ms on arm64.
- **Uses.** PLAN helper #23 (`shot --wait-frame`, black flag) and M3.
- **Risks.** `unchanged` must use a full-buffer hash, never a subsample.
- **Cost.** Small.

### G. Cheaper partial UI facts (avoid the work)

- **Which screen am I on:** `dumpsys window displays | grep mCurrentFocus|mFocusedApp` takes **28–42 ms (50–71×)** [M].
- **`dumpsys activity top` is unreliable:**
  - 51 ms on Settings;
  - **5053–5064 ms on the launcher (0.41×)** [M], probably a 5 s dump timeout in the launcher process [E].
- **Plan.** Expose `adb2 ui focus --json` on the `dumpsys window` route.
- **Risks.** None. Read-only, no root.
- **Cost.** Trivial.

### H. Downscale on the device (transport)

- **Measured** [M]: `--half` (2×2 box filter before encoding) is 4.76× on home and 1.49× on Settings, with 3× fewer bytes.
- **USB** [E]: also cuts transfer.
- **Not exact, by design.** For `--max-width` users: vision models resize anyway.
- **Cost.** Trivial.

### I. Kernel/OS angle: read the framebuffer or composer buffers directly

- `/dev/graphics/fb0` is gone or unused on modern devices, where composition goes through HWC/SurfaceFlinger [E].
- Reading SurfaceFlinger's buffers via `dmabuf` or `/proc` needs root and SELinux exceptions [E].
- Rejected: root-only, fragile across vendors, and no faster than a SurfaceFlinger capture (~50 ms including spawn here [M]).
  The same applies to kernel-level UI introspection, which has no equivalent of the accessibility tree.

## 3. Ranked recommendation

| rank | approach | expected gain | measured gain (emulator) | risk | cost |
|---|---|---|---|---|---|
| 1 | **A: resident UiAutomation helper for `ui dump`/`find`** + `uiautomator dump` routing + TTL/release + #59 auth | ~200–600× in session; ~150–300× per new CLI call [E] | **3.3–10 ms vs 1996–2085 ms**, `cmp`-identical, also across transitions; works where stock fails [M] | medium: exclusive slot (mitigated) | medium |
| 2 | **B: `shell -T 'screencap \| adb2-agent png-fast'`** as the default `screenshot` | 1.7–4.6× emulator; USB to be measured | **Settings 1.67×, home 4.61×**, pixel-identical [M] | low | small |
| 3 | A-cold: one-shot helper `ui dump` while no session is open | ~10× | 169–219 ms, `cmp`-identical; idle 0 only [M] | low (slot held briefly) | free with A |
| 4 | D-finding: route bulk `exec-out` output over `shell,v2` | ~3.5× on bulk output | 133 vs 472 ms for 10.5 MB, `cmp`-identical [M] | low (needs `-T`) | small, cross-cutting |
| 5 | C: `--format jpeg` (`-j` on API ≥ 36, helper JPEG) | 1.6–5× one shot, ~9× warm | 1.63× / 4.94× [M] | lossy, opt-in | trivial |
| 6 | G: `ui focus` from `dumpsys window` | 50–70× | 28–42 ms [M] | none | trivial |
| 7 | A-shot: warm helper screenshot, once it passes `pixcmp` | ~5× home | 123 ms vs 566, **not exact yet** [M] | medium | small on top of A |
| 8 | F: unchanged/black detection, dump diff, compact JSON | ~∞ on static screens [E] | — | exactness | small |
| 9 | H: `--half` / `--max-width` | 1.5–4.8× | 4.76× home [M] | not exact (by design) | trivial |
| 10 | E: MediaCodec stream (M5) | ≤33 ms frame age [E] | — | lossy, heavy | large |
| — | raw RGBA screenshots, I (framebuffer) | — | rejected | — | — |

**Build first.**
- **#1.** It is the largest measured ratio in the project, its output is byte-identical, and it unlocks `ui find/tap/wait`
  (helpers #4 and #21, M4, M10).
- **#2 in parallel.** It is small, exact and has no resident state. Fold #4 into the same work: B already depends on it.

**Kill tests.**
1. **USB phone, warm `ui dump`:** ≤ 20 ms and `cmp`-identical to stock on 3 apps and across transitions. If this misses, profile the channel:
   device time is only 2 ms.
2. **Helper alive:** `adb2 exec-out uiautomator dump /dev/tty` must return stock bytes (routed through the helper). A foreign stock
   `uiautomator dump` must succeed ≤ 1 s after `adb2 ui release`.
3. **#2 on the USB phone, home scene:** ≥ 2× stock `screencap -p` and pixel-identical. Otherwise the screenshot stays on the stock route (ADR-0004).

## 4. Equivalence evidence [M]

- **UI.**
  - `equivalence-ui.tsv` in every run: the cold helper (idle 1000), the warm helper (idle 0 and idle 1000) and a second stock dump are all `cmp`-identical to stock.
  - `transitions.tsv`: identical after 3 transitions; on About, stock fails while the helper answers.
- **Screenshots.**
  - `equivalence-shot.tsv`, `equivalence-shot-recheck.txt`, `equivalence-codec.tsv` and `ab-shellT.txt`: every B/D candidate is pixel-identical.
  - The warm helper is identical on Settings and not on home.
- **Coexistence.** `coexist.txt` in every run: helper ok → stock `uiautomator dump` **rc=137 Killed** → helper ok.

## 5. Probes and results

**Probes** (`bench/probes/screen-ui/`):
- `run.sh` (`SCENE=settings|home`) has three gates:
  - health: no stray `app_process`, stock dump works, screenshot not black;
  - settle: two identical raw frames;
  - load: `load1 < 5` before every A/B round and timed stage.
  It also freezes the status bar with SystemUI demo mode.
- `java/Adb2Ui.java` + `build.sh`: the helper.
- `rawenc/`: device/host codecs, `--half`, `--in`, and `pixcmp`.
- `ab.py`: rotated interleaved rounds. `followup.sh` reproduces the `-followup` run.
- `warm_client.py`, `coexist.py`, `transitions.py`.

**Results** (`bench/results/screen-ui/`):
- `20261221-013830` (Settings), `20261221-014901` (home), `20261221-015426` (home, short; holds the codec-losslessness evidence):
  quiet runs, with load1 checked per round.
- `20261221-020304-followup`: transitions, the raw/service A/B, and the `shell -T` screenshot A/B on both scenes.
- `20261221-010320-dry` and `20261221-011500`: taken at load1 13–70, **indicative only** (`HIGH-LOAD.md`). Their correctness results agree with the quiet runs.

## 6. Open

- **USB phone:** kill tests 1–3 (coordinator). How the phone's 1652 ms splits between encode and transfer is unknown.
- **`exec:` vs `shell,v2:` bulk gap:** the cause inside adbd is not profiled. Re-measure on USB, and check adb2's native `exec-out`.
- **Exact warm screenshot:** rank 7.
- **The unattributed ~0.8 s in stock `uiautomator dump`:** not profiled. It does not change the ranking.
- **Device CPU of the resident helper while idle:** not measured. It must be ~0 with TTL, and it is part of issue 1's acceptance.
