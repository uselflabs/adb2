# Research: bulk transfer and framework commands (WIP, paused 2026-12-21)

Status: **WIP**. Paused by the coordinator because the host was overloaded. Every timing taken so far was taken at load1 20–60 on a 10-core host (bench rule: <5). Those timings are **indicative only** and are not quoted as [M] below. Facts that don't depend on load (device files, AOSP source, verification results, compression ratios) are [M] or [C].

Refs #43. Probes: `bench/probes/bulk-and-framework/` (`run.sh`, `framework_probe.py`, `bulk_probe.py`, `compress_ratio.sh`).

## Load-independent findings so far

### F0. Nothing in pm/am/settings/input/wm starts app_process on Android 17 [M]
On the emulator image (Android 17, SDK 37), `/system/bin/{pm,settings,input,wm}` are two-line `sh` scripts running `cmd <service> "$@"`. `am` does the same except for `instrument`. Saved in `bench/results/bulk-and-framework/20261221-011429/device-wrappers.txt`. So one `adb shell pm list packages` costs: client spawn, then adbd forks `sh -c`, sh runs the `pm` script (which execs a second `sh`), that sh forks `cmd`, then a binder `shellCommand` into system_server. A resident dex helper therefore has to beat `abb`, not app_process.

### F1. `abb_exec:` / `abb:` run the command in adbd's resident `abb` process, with no sh or cmd fork [C]
- `daemon/abb_service.cpp` (android-17.0.0_r2) has a process-wide `static auto& abbp = *new AbbProcess;`. `sendCommand` starts `abb` only when `socket_fd_ == -1`, so it is started once and reused.
- `daemon/abb.cpp`: `execCmd` calls `cmdMain(..., RunMode::kLibrary)`, run in-process through `StartCommandInProcess`.
- `daemon/shell_service.cpp`: `ExecInProcess` runs the command on a detached `std::thread`.

### F2. `abb:` always reports exit code 1; `abb_exec:` folds stderr into stdout [M]+[C]
- [M] Stock `adb abb settings get global adb_enabled` prints `1` and exits 1. `adb abb settings get badns x` exits 1, while `adb shell settings get badns x` exits 255. `adb abb package path <missing>` exits 1, the same as shell.
- [C] Cause, in `daemon/shell_service.cpp` `Subprocess::WaitForExit()`: `int exit_code = 1;`. Its `waitpid` loop runs only `while (pid_ != -1)`, and `ExecInProcess` never sets `pid_`. So in-process commands always send exit 1, and `cmdMain`'s return value is dropped.
- [M] For `abb_exec:` and `exec:`, stderr arrives in the stdout stream: `Invalid namespace 'badns'` shows up as stdout, while stock puts it on stderr with exit 255.
- **Consequence for ADR-0004:** abb gives identical stdout on success paths (verified for pm list packages sorted, settings get/put, pm grant, am start, input, wm size), but it cannot reproduce stock's exit code or stderr split. Plain-mode `adb2 shell pm …` cannot route to abb as-is. Helpers and JSON mode can, as long as they verify the effect (read the setting back, check the grant). Two routes keep exit codes exact: `shell,v2:cmd <svc> …` (skips the wrapper script) and a resident dex helper that calls `IBinder.shellCommand` with a ResultReceiver, which receives the real result code.

### F3. Bulk: stock already compresses push, but not pull [C]
- `client/commandline.cpp`: push defaults to `CompressionType::Any`, pull to `CompressionType::None`. Override with `ADB_COMPRESSION` or `-z`/`-Z`.
- `client/file_sync_client.cpp` `ResolveCompressionType()`: zstd, then lz4, then brotli. Files under `SYNC_DATA_MAX` (64 KiB) go through `SendSmallFile` uncompressed.
- Multi-file push uses one `SyncConnection` with up to `max_deferred_acks = 128` in flight. Stock push is already pipelined.
- `push --sync` on a tree compares size and mtime (`check_timestamps`). A single file compares mtime only.
- `daemon/file_sync_service.cpp`: no fsync; uses `posix_fadvise(SEQUENTIAL|NOREUSE|WILLNEED)`.
- The emulator advertises `sendrecv_v2`, `_brotli`, `_lz4`, `_zstd` and `_dry_run_send` [M].

### F4. Payload compressibility (host, deterministic) [M]
From `bench/results/bulk-and-framework/20261221-011429/compress-ratios.md` (compressed size / original size):

| payload | zstd -1 | zstd -3 | lz4 -1 | brotli -q1 |
|---|---:|---:|---:|---:|
| random 100 MiB | 1.000 | 1.000 | 1.000 | 1.000 |
| real APK, first 100 MiB (largest APK on the image) | 0.486 | 0.438 | 0.627 | 0.488 |
| image text configs (xml/json/rc, 2.9 MB) | 0.094 | 0.083 | 0.145 | 0.104 |
| screenshot PNG | 1.000 | 1.000 | 1.000 | 1.000 |
| 1000×4 KiB random tree as tar | — | 1.008 | — | — |

On a link-bound USB 2.0 transfer, a pull with zstd should take about 0.45× the bytes for APKs and about 0.1× for text [E]. This holds only while device-side compression keeps up with ~35 MB/s, which still needs measuring on the phone.

### F5. Other verified mechanics [M]
- adbd creates pushed files as mode 0666 for the shell uid whatever mode the client sends (stock push and a raw SEND with 0100644 both give 0666).
- Directory push into an existing directory nests (`push small dst` gives `dst/small/…` when `dst` exists), just like `cp`.
- `exec:` has no stdin EOF through the server. toybox `tar -x` reads past the trailer to EOF, so a tar stream over `exec:` needs `head -c <len> | tar -x` (or shell,v2 CLOSE_STDIN).
- Content and mode+mtime match stock for all three routes of a 1000×4 KiB tree (stock push, raw pipelined sync v1, tar over `exec:`).

## Indicative timings (high load, NOT [M]; must be re-taken)
Emulator. From smoke runs at load1 20–60 with n=2–3:
- Framework, resident-client routes compared with stock `adb shell`: the abb routes were about 5–20× faster than stock and about 3–15× faster than shell,v2 in every case. `shell,v2:<cmd>` alone was about 1–3×. The ordering was stable, but sd was larger than the mean.
- 1000×4 KiB push: stock 4.6–6.9 s, raw pipelined sync 5.4–6.0 s, tar over `exec:` 2.8–5.6 s. Stock was 208 ms when the host was quiet, so these are host-starved.
- Skip-unchanged 1000 files: stock `push --sync` 179–193 ms, one `exec:` find+stat listing 207–301 ms, one `exec:` md5sum listing 479–1733 ms. Stock `--sync` is already cheap, so the listing route needs an in-process agent to win.

## Left to do on resume
1. Rerun `SERIAL=emulator-5566 ANDROID_ADB_SERVER_PORT=5137 ROUNDS=20 BIG_ROUNDS=3 bench/probes/bulk-and-framework/run.sh` on a quiet host. Saves to `bench/results/bulk-and-framework/<ts>/`. Then a second stock run for drift.
2. Add a tap-landing check (tap a known Settings row, check focus changes to SubSettings). `input tap` is currently only output-compared.
3. Big transfers: push/pull with `-Z`, default, lz4 and zstd for random, APK and text payloads (part of `run.sh`, not run yet).
4. Write the ≥5-approach analysis: abb routing, `shell,v2:cmd`, resident dex helper (shellCommand + ResultReceiver, warm caches via getChangedPackages/ContentObserver), Rust binder client (rsbinder) in adb2-agent, pull compression default, tar/agent small-file stream, agent-side hash-skip, parallel streams/delayed_ack (USB-bound, [E]/[C]). Add the ranked recommendation, then the issues and the PR.
