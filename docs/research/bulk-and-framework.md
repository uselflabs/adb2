# Bulk transfer and framework commands: where adb2 can beat stock (researched 2026-12-21)

Question (epic #43, ADR-0004, the "explore before falling back" rule in `CLAUDE.md`):
1. File transfer. Push/pull of 100 MiB is at the USB 2.0 ceiling (~2.9 s). Push of 1000 × 4 KiB took 383 ms on USB and 208 ms on the emulator.
2. Framework commands that feel slow: `pm list packages` (native 86 vs stock 74 ms on USB, a miss), `am start`, `pm grant`, `settings get/put`, `dumpsys`, `input tap`.

What is the fastest *correct* route for each?

**Sources.** AOSP `packages/modules/adb` at `android-17.0.0_r2`, local checkout `/Users/tronglb/Task/aosp-src/packages_modules_adb` (commit `9a91d7d1`). Line numbers are at that tag.
**Probes.** `bench/probes/bulk-and-framework/`. `run.sh` is the entry point. It writes `env.txt` and the device wrapper scripts, then every probe verifies its bytes against stock before timing.
**Labels.** As in `docs/PLAN.md`: [M] measured (with the result dir), [C] cited, [E] estimate.
**Transport.** Every [M] here is emulator TCP (AVD `Pixel_10_b`, Android 17 / SDK 37, Apple M2 Pro host). USB numbers are [E] until a phone run exists.

> **Measurement conditions.** The host is shared. load1 was 3.7–6.0 during the bulk run (`20261221-025107`) and higher during the framework run (see §3). The bench rule asks for load1 < 5, so treat the absolute times as somewhat inflated. Every route was interleaved per round in one process, with the stock CLI in the same rounds, so the *ratios* are the result. Earlier runs at load1 20–60 (WIP commit 886b57c, `20261221-011429`, INCOMPLETE) showed the same ordering and are not quoted.

## TL;DR

| # | Finding | Evidence |
|---|---|---|
| 1 | **`exec:` (= `exec-out`) is slow because adbd gives it a PTY.** It moves bytes at 26 MB/s, against 175 MB/s for `shell,v2,raw:`. With the same shell protocol, adding a PTY (`shell,v2,pty:`) drops to 16 MB/s. Never move bulk bytes over `exec:`. | [M] `pty_vs_pipe.json`; [C] `daemon/services.cpp:398-400`, `daemon/shell_service.cpp:832-847` |
| 2 | **Many small files: one tar stream over `shell,v2` stdin is 6.1× stock push.** 1000 × 4 KiB took 33.0 ms against 200.4 ms, with content, mode and mtime identical. Raw pipelined sync gets only 1.09×: the per-file cost is inside adbd's sync service, not the client. | [M] `small` |
| 3 | **Compression has to adapt to the link.** On the emulator, stock's default push compression *loses* (APK: zstd 300 ms vs `-Z` 201 ms). Pull with zstd *wins* 1.42× on a real APK (340 vs 482 ms), and stock pull defaults to no compression. On USB 2.0 a 0.44 ratio should mean about 2× on pull and push of APKs [E]. | [M] `big`, `compress-ratios.md`; [C] `client/commandline.cpp` |
| 4 | **Skip-unchanged: one listing beats `push --sync` 1.9×** (13.2 vs 25.5 ms for 1000 unchanged files). An on-device md5 listing (23 ms) still beats stock while also catching content changes that mtime misses. | [M] `skip` |
| 5 | **Framework CLIs on Android 17 are `sh` wrappers around `cmd`.** No app_process is involved, so the remaining fork chain is adbd → `sh -c` → `sh pm` → `cmd`. `abb_exec` removes all of it, but `abb:` always exits 1 and `abb_exec:` merges stderr into stdout. Plain mode needs exact exits, so the plain-mode route is `shell,v2:cmd <svc>` and the abb route is for helpers and JSON (#57). | [M] `device-wrappers.txt`, §3; [C] `daemon/shell_service.cpp` `WaitForExit` |

## 1. Facts the approaches build on

### 1.1 Why `exec:` is slow (answers #75)
- `exec:<cmd>` calls `StartSubprocess(name, nullptr, SubprocessType::kRaw, SubprocessProtocol::kNone)` (`daemon/services.cpp:398-400`).
- The 4-argument `StartSubprocess` turns *raw + no protocol* into a PTY: "If we aren't using the shell protocol we must allocate a PTY to properly close the subprocess" … `if (protocol == kNone && type == kRaw) { … type = SubprocessType::kPty; make_pty_raw = true; }` (`daemon/shell_service.cpp:832-847`). It needs the PTY so that SIGHUP reaches the child when the client goes away.
- With no protocol, the PTY master fd itself becomes the local socket (`ConnectProtocolEndpoints`, `shell_service.cpp:464-467`). So every byte crosses the tty layer.
- `shell,v2,raw:` uses socketpairs and a `MAX_PAYLOAD` buffer (`shell_protocol.h:101`, `kBufferSize = MAX_PAYLOAD`).
- **Discriminating probe** [M] (`pty_vs_pipe.py`, 32 MiB of zeros, 8 interleaved rounds, `20261221-025107/pty_vs_pipe.json`):

| service | PTY? | protocol | median | MB/s |
|---|---|---|---:|---:|
| `exec:` | yes (raw mode) | none | 1290 ms | 26.0 |
| `shell,raw:` | yes (raw mode) | none | 1282 ms | 26.2 |
| `shell,v2,pty:` | yes | shell | 2121 ms | 15.8 |
| `shell,v2,raw:` | **no** | shell | **191 ms** | **175.3** |

  The two shell-protocol rows differ only in the PTY, and they differ 11×. So the PTY is the cost, not the protocol. This also explains screen-ui's 133 vs 472 ms (`docs/research/screen-ui.md`).
- The likely mechanism [E]: tty reads return small chunks, and each local-socket `A_WRTE` waits for an `A_OKAY` when there is no `delayed_ack`. Throughput then becomes chunk size divided by the round-trip time. Packet sizes were not traced (needs `ADB_TRACE` on a dedicated server).
- **Consequences.**
  - adb2's native `exec-out` and every agent stream should run over `shell,v2,raw:` and demux, keeping `exec:` only where stock-identical behaviour forces it.
  - Stdin is affected too. The tar stream over `exec:` (244 ms) is *slower* than stock push, while the same stream over `shell,v2` takes 33 ms. A 100 MiB push over `exec:` stdin takes 3998 ms, against 293 ms over `shell,v2` stdin.
- Single 100 MiB stream [M] (`stream`, 15 rounds), median ms:

| direction | stock CLI | raw sync | raw `shell,v2` | raw `exec:` |
|---|---:|---:|---:|---:|
| pull | 471.9 (`pull -Z`) | 481.7 (RECV v1) | 703.6 | 4532.9 |
| push | 200.5 (`push -Z`) | 191.6 (SEND v1) | 292.7 (stdin) | 3997.6 (stdin) |

  For one big file, sync stays the right service: it reads straight from the file, with no socketpair hop or frame headers. A raw client gains nothing on the emulator (0.98–1.05×), so the gains are in B–D, not in single-stream speed.

### 1.2 Stock sync is already pipelined and compresses push only [C]
- `do_sync_push` uses one `SyncConnection` for all sources, with `max_deferred_acks = 128` (`client/file_sync_client.cpp`).
- Push defaults to `CompressionType::Any`, pull to `CompressionType::None` (`client/commandline.cpp`, `adb_commandline`). `ADB_COMPRESSION` and `-z`/`-Z` override the default. `ResolveCompressionType()` prefers zstd, then lz4, then brotli.
- Files under `SYNC_DATA_MAX` (64 KiB) are always sent uncompressed with `SendSmallFile`.
- The daemon does `open(O_EXCL)` → `posix_fadvise` → write → close → `lutimes` per file, with no fsync (`daemon/file_sync_service.cpp` `handle_send_file`).
- **So stock's small-file cost is per-file work in adbd plus per-file packets, not a client stall.** A raw pipelined client measured only 1.09× (184.3 vs 200.4 ms) [M].

### 1.3 Framework commands [M]+[C]
- `/system/bin/{pm,settings,input,wm}` are `#!/system/bin/sh` + `cmd <service> "$@"`. `am` is the same except for `instrument` (`device-wrappers.txt`). `dumpsys` is native and calls `IBinder::dump` directly (`frameworks/native/cmds/dumpsys/dumpsys.cpp`).
- abb is resident: `static auto& abbp = *new AbbProcess;` starts `abb` once (`daemon/abb_service.cpp`), and `abb.cpp` runs `cmdMain(..., RunMode::kLibrary)` on a thread (`shell_service.cpp` `ExecInProcess`).
- **`abb:` always reports exit 1** [M]+[C]. Stock `adb abb settings get global adb_enabled` exits 1, while `adb shell` exits 0 and `badns` gives 255. The cause is in `Subprocess::WaitForExit()`, which starts with `int exit_code = 1;` and only updates it in a `waitpid` loop that runs `while (pid_ != -1)`. `ExecInProcess` never sets `pid_`.
- `abb_exec:` and `exec:` deliver stderr inside stdout [M]: `Invalid namespace 'badns'` arrives as stdout.
- Two hangs were observed [M]. During timing, `abb_exec:activity start -W` blocked for over 60 s twice, with an abb binder thread stuck in `binder_thread_read`. Prep now uses `shell,v2 am start -W`. Any abb route needs a timeout and a pre-run-safe fallback.

### Drift check (adb-bench rule)
Second bulk session `bench/results/bulk-and-framework/20261221-030832` (10 rounds, load1 4.6–5.9) against `…/025107`. Every stock median agrees within 15%: stock push +3.0%, `push --sync` +5.5%, `pull -Z` +7.0%, `push -Z` +1.7%. The route ratios hold: tar over `shell,v2` 5.97× (run A 6.07×), listing skip 1.98× (1.93×). The PTY probe drifted +17–26% in absolute time as load rose, but its ratios are stable: `shell,v2,pty`/`shell,v2,raw` 10.9× (11.1×), `exec:`/`shell,v2,raw` 7.1× (6.7×). Table: `20261221-030832/drift.md`.

## 2. Approaches (by angle)

Each entry gives mechanism → expected gain → risks → cost.

### A. Protocol: never use `exec:` for bytes; demux `shell,v2,raw:` (transfer + device process model)
- **Mechanism.** §1.1. Use `shell,v2,raw:` for every streamed output and input (exec-out replacement, agent channel, tar, screencap). Close stdin with `kIdCloseStdin` (`shell_protocol.h` id 4), which also gives tar a clean EOF; that is impossible over `exec:`, which needed a `head -c` hack.
- **Gain.** 6.8× on raw output [M] (32 MiB: 1290 → 191 ms). 13.7× on raw stdin [M] (100 MiB: 3998 → 293 ms). B and D depend on it.
- **Risks.**
  - Plain-mode `adb2 exec-out` must stay byte-identical. shell,v2 raw has no PTY, so a child that never reads or writes won't get SIGHUP from the PTY. adbd sends SIGHUP itself for the shell protocol (comment at `shell_service.cpp:833-839`).
  - A device without `shell_v2` (API < 24) keeps `exec:`.
- **Cost.** Small: the codec exists in `adb2-proto/src/shell.rs`.

### B. Many small files as one stream (host process + device process model)
- **Mechanism.** The host builds a ustar stream (mode and mtime preserved). The device runs `mkdir -p D && tar -xf - -C D -o` under `shell,v2,raw:`. Stdin goes in 64 KiB packets, then CLOSE_STDIN. Later the resident `adb2-agent` can do the extraction itself, which saves the toybox exec and enables zstd framing. Pull is symmetric: `tar -cf - …` on the device, demuxed on the host.
- **Gain.** **6.1×** [M]: 1000 × 4 KiB in 33.0 ms against stock's 200.4 ms (min 30.8 vs 193.0). Content (md5 tree), mode and mtime match stock. On USB [E], stock took 383 ms. The tar stream is 4.2 MB of payload plus a handful of packets instead of about 3000 sync messages, so ≈ 4.2 MB / 35 MB/s + a fork ≈ 150 ms, about 2.5×. Most of the USB gain comes from removing per-file round trips and packets, which still needs measuring.
- **Risks.**
  - Semantics differ from `adb push`: symlinks, an existing target (nesting like `cp`), `--sync` and permissions. Push writes 0666 for the shell uid whatever the host mode [M]; tar must match, and the probe does that.
  - toybox tar quirks: it reads past the trailer to EOF, so CLOSE_STDIN is required.
  - Path validation: no `..` and no absolute members.
  - A partial failure mid-stream is not per-file atomic. Report it in JSON with `via`, and in plain mode use it only for `adb2 sync`/helpers, never silently for `adb2 push` until a differential suite passes.
- **Cost.** Medium: a tar writer exists in Rust (the `tar` crate), and the remote half is toybox. Agent-side extraction comes later.

### C. Adaptive compression per payload and link (protocol, sync v2)
- **Mechanism.** Sync v2 `SND2`/`RCV2` with `kSyncFlagZstd = 4` / `kSyncFlagLZ4 = 2` (`file_sync_protocol.h`). Decide per file, from a ~64 KiB sample's ratio, the link rate (measured on the first MiB), and the device's decompression rate. Fast link plus incompressible data: none. USB 2.0 plus APK/text: zstd. Pull too, which stock never compresses by default.
- **Gain** [M] on the emulator (`big`, 3 interleaved rounds, all md5-verified):

| payload (ratio zstd-3) | push `-Z` | push default (stock) | pull default (stock) | pull zstd |
|---|---:|---:|---:|---:|
| random 100 MiB (1.00) | 200.5 | 210.0 | 505.9 | 506.1 |
| real APK 100 MiB (0.44) | **200.8** | 300.3 | 481.8 | **339.7** (1.42×) |
| text configs 2.9 MB (0.08) | 24.6 | 23.1 | 30.3 | **23.4** (1.29×) |

  - On the emulator, choosing `-Z` for APK push beats stock's default by 1.50×, and pull zstd beats it by 1.42×.
  - On USB 2.0 (~35–40 MB/s link, [C] PLAN §1), the byte count dominates. APK push/pull should approach the ratio, about 2.1–2.3× faster [E], provided device zstd keeps up. Text should be ~5–10× [E].
- **Risks.** Compression costs device CPU and battery. Needs the `sendrecv_v2_*` features; the emulator advertises all of them [M]. Kill test: on a USB phone, pull zstd of the APK fixture ≥ 1.6× stock pull. Otherwise keep stock's defaults.
- **Cost.** Medium: sync v2 codec in `adb2-proto` plus a zstd dependency.

### D. Avoid the work: skip-unchanged by listing or hash (caching)
- **Mechanism.** One `exec:`/`shell,v2` call returns `size mtime path` for the whole tree (`find … -exec stat -c '%s %Y %n' {} +`). The host diffs it and sends only the changed files through B or C. The hash mode (`md5sum`, or the agent's in-process BLAKE3 later) catches same-size, same-mtime edits that stock `--sync` misses.
- **Gain** [M] (1000 unchanged files):
  - stock `push --sync` 25.5 ms;
  - listing 13.2 ms (**1.93×**);
  - md5 listing 23.0 ms (1.11×, and catches more changes).
  - Report it as "skipped 4,096,000 bytes" (adb-bench rule). On USB [E], stock --sync's lstat round trips are pipelined, so the win is mostly the client spawn (~15 ms) plus fewer packets.
- **Risks.** Clock and mtime precision (stock compares whole seconds). Toybox `find -exec +` and `stat -c` availability on old devices; fall back to stock.
- **Cost.** Small for the listing. The hash mode with the resident agent is #56/#59.

### E. Framework: route by mode (device process model, Android framework)
- **Mechanism.**
  - (i) `shell,v2:cmd <svc> …` replaces `shell,v2:pm …`. It drops the wrapper script, so one fewer sh exec, and keeps exact stdout, stderr and exit.
  - (ii) `abb_exec:<svc>\0…` uses adbd's resident abb: no sh, no `cmd` fork. Only for helpers and JSON, with an effect check, because exit codes are lost (#57).
- **Gain** [M] (§3): `shell,v2:cmd` 2.1–3.2× stock, exact; `abb_exec` 4.5–19× stock (helpers and JSON).
- **Risks.** abb's exit code is always 1, and its stderr merges into stdout. A `start -W` through abb hung twice, so every abb call needs a timeout and must be pre-run-safe. On Android < 11 there is no `abb_exec`.
- **Cost.** Small; already ticketed as #57. This research adds the plain-mode `shell,v2:cmd` route, which #57 does not cover.

### F. A resident dex helper that calls binder directly (Android framework API)
- **Mechanism.** A small jar started once through `app_process` (the dex helper already in PLAN §3, also wanted for UiAutomation by #73) and kept warm.
  - It calls `IBinder.shellCommand(in, out, err, args, callback, ResultReceiver)`, the same entry point `cmd` uses. The ResultReceiver returns the **real exit code**, with stderr on its own fd. That gives abb speed with stock-exact results, which plain mode could use.
  - Typed fast paths:
    - `Settings.Global/Secure/System` through `IContentProvider.call` (no shell parsing);
    - `IPackageManager.getInstalledPackages` plus `getChangedPackages(sequence)`: the package list is cached and only re-fetched when the sequence number moves;
    - `InputManager.injectInputEvent` for taps and keys (no `cmd input` parse; multi-touch and gestures possible);
    - `BatteryManager` sticky intent and `IWindowManager` for `wm size`/focus, without a full `dumpsys`.
- **Gain** [E].
  - Per call ≈ an abb_exec round trip (~1 link RTT plus the binder call). Cached `pm list packages` ≈ one RTT, about 1 ms on the emulator and ~5 ms on USB, against stock's 74 ms on USB.
  - Cold start of `app_process` is ~300–600 ms [E], paid once per boot or session, so it is a loss for one-shot CLI calls (ADR-0004 §4) and a win in `serve`/helpers.
- **Risks.** Hidden-API drift across Android versions (needs per-API-level tests). SELinux: runs as shell uid, like `cmd`, so the same permissions. Lifecycle: needs the slot/TTL management that #73 designs. The bar to clear is abb, not app_process (§1.3), so ship only where the measured gain over abb is large (caching) or where abb is wrong (exit codes).
- **Cost.** Large: a Java/Kotlin build, a dex in the release, and a protocol. Shared with #73 (UiAutomation) and #77 (input), which lowers the marginal cost.

### G. Rust binder client inside `adb2-agent` (OS/kernel)
- **Mechanism.** Speak `/dev/binder` from the static Rust agent (prior art: the `rsbinder` crate). Look up the service by name and send `SHELL_COMMAND_TRANSACTION` with the three fds and a ResultReceiver.
- **Gain** [E]. The same as F, without the JVM cold start (agent start ≈ a few ms).
- **Risks.**
  - Parcel formats and the AIDL stability levels change across releases.
  - The ResultReceiver needs a local binder object (the agent must host a binder node).
  - Typed calls (getInstalledPackages) need hand-written parcels per API level.
  - High maintenance.
- **Cost.** Very large. Park it behind F, and revisit only if F's cold start blocks a one-shot win.

### H. Parallel streams and transport (transport/hardware)
- **Mechanism.** N sync connections at once, or `delayed_ack` burst mode (#80), or our own USB transport (M9).
- **Gain** [E]+[C].
  - On USB 2.0 the bulk endpoints are already saturated by one stream (~35–40 MB/s, PLAN §1). Parallel streams cannot add link bandwidth; they help only when one side is CPU- or flash-bound per stream, such as zstd at a high level on a slow phone.
  - AOSP's own data: burst mode goes 202 → 341 MB/s on USB 3 (`docs/dev/delayed_ack.md`), so delayed_ack is the lever for USB 3, not parallelism.
  - On the emulator, a single sync stream already does ~500 MB/s push.
- **Risks.** Ordering and atomicity across streams; more adbd threads.
- **Cost.** Medium. Not worth building before a phone run shows a CPU-bound case.

### I. Avoid the transfer entirely (caching/speculation)
- **Mechanism.** A content-addressed device cache (M6): each pushed blob lives under `/data/local/tmp/.adb2/cas/<blake3>`, and a re-push of a known blob becomes a device-side `cp --reflink`/hardlink.
- **Gain** [E]. Repeat deploys of unchanged assets cost one listing (§D), about 13 ms, regardless of size.
- **Risks.** Disk use (needs a GC policy); hardlinks into app dirs are not possible (different uid). It helps `/data/local/tmp` workflows and install staging only.
- **Cost.** Medium. Builds on D and #56.

## 3. Framework run (emulator)

Run `bench/results/bulk-and-framework/20261221-030133`: 12 interleaved rounds, every route verified first (67/69 route checks equal; the 2 misses are the expected stderr-in-stdout of `exec:`/`abb_exec` on the error case), 0 timeouts. Effects are read back through stock: setting value, `granted=true`, Settings focused after `am start`, focus left Settings after HOME, and **the tap lands**, moving focus from `.Settings` to a sub-page for every route. **Load warning:** load1 rose from 4.2 to 14.7 during the run, and stock `pm list packages` took 45.5 ms here against 30.1 ms in PLAN §1's quiet baseline. The absolute times are inflated, and the ratios are same-round comparisons. Median ms (× vs stock):

| command | stock `adb shell` | `shell,v2` (adb2 native today) | `shell,v2:cmd <svc>` | `abb_exec` | `abb` |
|---|---:|---:|---:|---:|---:|
| pm list packages | 45.5 | 25.1 (1.8×) | 20.3 (2.2×) | 8.1 (5.6×) | 10.0 (4.5×) |
| pm path (error: unknown pkg) | 47.3 | 26.9 (1.8×) | 22.2 (2.1×) | 3.5 (13.4×) | 5.9 (8.0×) |
| settings get | 54.8 | 24.4 (2.2×) | 17.6 (3.1×) | 2.9 (19.0×) | 3.9 (13.9×) |
| settings get (error: bad ns) | 40.8 | 25.7 (1.6×) | 17.9 (2.3×) | ≠ stock (stderr merged) | 4.6 (8.9×, exit ≠) |
| settings put | 50.5 | 23.1 (2.2×) | 22.6 (2.2×) | 4.4 (11.4×) | 4.1 (12.3×) |
| pm grant | 60.7 | 28.0 (2.2×) | 27.1 (2.2×) | 4.6 (13.1×) | 4.3 (14.0×) |
| am start (cold, after force-stop) | 97.5 | 65.5 (1.5×) | 44.6 (2.2×) | 16.6 (5.9×) | 26.6 (3.7×) |
| input keyevent HOME | 92.3 | 40.9 (2.3×) | 28.4 (3.2×) | 20.6 (4.5×) | 12.9 (7.2×) |
| input tap (no-op at 1,1) | 83.7 | 52.2 (1.6×) | 63.6 (1.3×) | 13.8 (6.1×) | 26.3 (3.2×) |
| input tap (lands on a Settings row) | 42.5 | 21.9 (1.9×) | 18.0 (2.4×) | 6.2 (6.8×) | 9.6 (4.4×) |
| wm size | 53.5 | 27.0 (2.0×) | 19.4 (2.8×) | 4.0 (13.2×) | 4.2 (12.6×) |
| dumpsys battery | 38.5 | 16.1 (2.4×) | — | `exec:` 18.8 (2.0×) | — |

Reading the table:
- **Plain mode** (exact stdout, stderr and exit): `shell,v2:cmd <svc>` is the best exact route at 2.1–3.2× stock, against 1.5–2.4× for today's `shell,v2:<wrapper>`. Dropping the wrapper script is worth ≈ 1.1–1.5× by itself. `dumpsys` has no wrapper, so it stays on `shell,v2`.
- **Helpers and JSON:** `abb_exec` is 4.5–19× stock and 2.5–8× faster than today's native route. #57 already tickets this, and this run backs it with effect checks, including a tap that lands.
- The USB miss (`pm list packages` native 86 vs stock 74 ms) came from the device side (sh + sh + cmd fork) plus the USB round trips. `shell,v2:cmd` removes one exec. abb_exec removes all three [E]: ≈ 8–12 ms on USB (#57's estimate).
- The input rows have the largest spread (sd ≈ mean) because the input dispatcher waits for the window. The no-op tap at (1,1) on the status bar shows `shell,v2:cmd` slower than `shell,v2` in this run, which is within that noise.

## 4. Ranked recommendation

| rank | approach | expected gain | measured (emulator) | risk | cost | kill test |
|---:|---|---|---|---|---|---|
| 1 | **A. `shell,v2,raw:` for every byte stream, never `exec:`** | 6–14× on streamed bytes | 6.8× output, 13.7× stdin [M] | low | small | USB phone: `shell,v2` ≥ 2× `exec:` for 32 MiB, byte-identical |
| 2 | **B. Many-file push/pull as one tar stream over `shell,v2`** | 6× emu, ~2.5× USB [E] | **6.1×** (33.0 vs 200.4 ms), identical content, mode and mtime [M] | medium (semantics) | medium | USB: 1000 × 4 KiB ≤ 0.5× stock push, and a differential tree test (content, mode, mtime, symlinks) |
| 3 | **C. Adaptive compression, incl. pull** | 1.4–1.5× emu, ~2× USB on APKs [E] | pull zstd 1.42×, push `-Z` 1.50× vs stock default [M] | low | medium | USB: APK pull zstd ≥ 1.6× stock pull |
| 4 | D. Listing or hash skip | 1.9× on unchanged trees | 1.93× (listing), 1.11× (md5) [M] | low | small | USB: ≥ 1.5× stock `push --sync` |
| 5 | E. `shell,v2:cmd` plain mode + abb for helpers (#57) | 2–3× exact; 5–19× helpers | `shell,v2:cmd` 2.1–3.2×, abb_exec 4.5–19× [M, load 4–15] | low/medium | small | #57's kill test |
| 6 | F. Resident dex helper (exact exits, typed calls, package-list cache) | ~1 RTT per warm call [E] | not probed | medium | large (shared with #73/#77) | warm `pm list packages` ≤ 10 ms on USB with output identical to stock |
| 7 | I. Content-addressed cache | size-independent re-push [E] | — | medium | medium | M6's kill test |
| 8 | H. Parallel streams / burst | link-bound on USB 2.0 [C] | — | medium | medium | #80 |
| 9 | G. Rust binder client | as F, minus JVM start [E] | — | high | very large | only if F's cold start blocks a win |

**Build first:** A, which is a prerequisite and also fixes #75, then B and C together as the `adb2 sync`/`push`/`pull` engine (#41). Each stays behind ADR-0004's route table until the USB kill test passes. Tickets: A + B + D are **#88**, C is **#89**, and E's plain-mode `shell,v2:cmd` route plus the abb data went to **#57** as a comment. The #75 root cause is posted there.

## 5. Open questions
- USB phone numbers for A–D: everything here is emulator TCP.
- Packet-level confirmation of the PTY chunk-size mechanism (`ADB_TRACE=packets` on a dedicated server).
- Device-side zstd throughput on a mid-range phone (does decompression keep up with 40 MB/s?).
- The abb `start -W` hang: does it reproduce with stock `adb shell am start -W`, or is it abb-specific?

## 6. Probes and results (committed)
- `bench/probes/bulk-and-framework/run.sh`: entry point. Env `SERIAL`, `ANDROID_ADB_SERVER_PORT`, `ROUNDS`, `BIG_ROUNDS`, `WHICH`.
- `bulk_probe.py`: `small`, `skip`, `stream`, `big`, each verified (md5 tree, mode+mtime, md5 per transfer) before timing.
- `framework_probe.py`: stdout, stderr and exit compared with stock; effects read back (settings put, pm grant, am start, keyevent HOME, tap landing on a Settings row).
- `pty_vs_pipe.py`: the PTY-vs-protocol discriminator. `compress_ratio.sh`: payload ratios. `chunk_sizes.py`: inconclusive (TCP coalescing), kept for the trace follow-up.
- Results: `bench/results/bulk-and-framework/20261221-025107/` (bulk, pty_vs_pipe, ratios, device wrappers) and `bench/results/bulk-and-framework/20261221-030133/` (framework).
