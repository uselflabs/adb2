# adb2 — plan

Goal: a Rust replacement/accelerator for Google platform-tools `adb`, ~x100 faster where physics allows,
with helpers that collapse multi-step chores into one call, and an interface built for AI agents.
Where x100 is impossible, this plan states the measured floor and the best achievable ratio.

Status: **Phase 0 done** (environment, baseline, floors). The plan, both ADRs, and the phase and moonshot order were approved by the user on 2026-12-20. **Phase 1 perf sign-off done (2026-12-21, #6):** `adb2 shell true` 6.8 ms on the emulator [M] (exit criterion <= 8 ms), `BENCH_VERIFY_ONLY=1` 14/14, see `bench/results/phase1-signoff/AUDIT.md`; the compat-auditor report is still to be linked in #6.

**Verification labels** — every number in this repo carries one:
- **[M]** measured here; the result dir is cited.
- **[C]** cited from a primary source; the URL or path is given. Not yet reproduced by us.
- **[E]** estimate or target. Unverified until an `adb-bench` run promotes it to [M].

## 1. Evidence (baseline, 2026-12-20) — all [M] unless tagged

Raw data: `bench/results/stock-adb/20261220-170157/` (`SUMMARY.md` = stock adb via hyperfine; `FLOOR.md` = raw-protocol probe
`bench/probes/floor_probe.py`; `DEVICE_SIDE.md` = timings taken inside the device shell; `x_rust_spawn_floor.json`).
Setup: Apple M2 Pro, stock adb 1.0.41 / platform-tools 37.0.0, emulator Pixel_10_b (Android 17, arm64, settled ≥5 min after boot),
private adb server on port 5137. This is emulator transport, not USB. Re-baseline on a real phone before claiming USB numbers.
Validated by a second stock run, `20261220-170357`: `bench/compare.py … --max-drift 15` shows every median within 11.5%, except uidump, which is bimodal at 2104 / 2723 ms.
The earlier run `20261220-165545` is **INVALID**: about 2× slower, host-only commands included. The cause was not isolated (post-boot activity or a concurrent cargo build); see `INVALID.md` in that dir.

| Workload | stock adb median ms (mean ± sd) | Measured floor, median ms | How the floor was measured |
|---|---:|---:|---|
| `adb version` (host only) | 13.4 (13.4 ± 0.5) | 2.0 | empty `adb2` release binary (process spawn) |
| `adb devices` | 14.9 (14.9 ± 0.5) | 0.38 | raw `host:devices` on the server socket, no process |
| `adb shell true` | 20.6 (20.7 ± 0.8) | 5.4 | raw `shell,v2:true` (device-side `true` alone: 2–3) |
| `adb shell getprop X` | 23.0 (23.4 ± 2.5) | 6.9 | raw shell,v2 (device-side getprop alone: 4–6) |
| `adb shell pm list packages` | 30.1 (31.3 ± 3.9) | 3.4 | `abb_exec:package\0list\0packages` (no sh, no `cmd` fork) |
| 50× `adb shell getprop`, sequential | 1140.7 (1136.3 ± 20.1) | 120.8 (one shell, 50 forks) · 194 (persistent sh, 50 round trips) | raw shell,v2 |
| push 100 MiB random | 199.7 (≈ 500 MB/s) | link/flash bound | — |
| pull 100 MiB | 428.4 | link/flash bound | — |
| push 1000 × 4 KiB | 215.3 | not yet measured | — |
| `exec-out screencap -p` | 595.1 (593.9 ± 13.0) | on device: PNG 522–611, raw capture 63–69 | timed inside device shell |
| `exec-out uiautomator dump` | 2104–2723 (bimodal across runs) | on device: 2126–2134 (JVM start + dump) | timed inside device shell (one sample of −2048 ms was a clock artefact and is discarded) |

What the numbers say:
1. **Client overhead is ~15 ms per call** (shell true: 20.6 stock vs 5.4 raw). A persistent client removes it, giving 3–4× on a single shell call and ~9× on `pm`-style calls via abb_exec. *These ratios come from a Python probe. The Rust client is not measured yet.*
2. **On the emulator, the device fork is now the bigger part of what remains.** `true` costs 2–3 ms and `getprop` 4–6 ms on the device. Going further needs a resident device-side helper (`adb2-agent`) that runs ops without fork. The agent binary has been built and run on this emulator (smoke test only).
3. **Bulk bytes are bounded by the link and the device.** The emulator does ~500 MB/s push. [C] AOSP's own numbers (`docs/dev/internals.md`, `delayed_ack.md`; Pixel 8 USB: push 143 MiB/s, pull 190 MiB/s; burst 202→341 MB/s) show host CPU is not the limit. x100 on bulk transfer is physically impossible. The only "x100" there is avoided work (unchanged files skipped).
4. **Heavy agent ops are slow on the device, not in adb.** PNG encoding takes ~550 ms and uiautomator's JVM start + dump ~2.1 s. The win is a warm device-side helper plus encoding on the host or with lz4/zstd.

### 1.1 Re-measured at the phase 1 sign-off (2026-12-21) — all [M]

Same host, a fresh read-only Pixel_10_b instance (emulator TCP) and the Galaxy A04-class phone `usb-a04` (USB 2.0), stock adb
1.0.41 / 37.0.0. Stock runs validated by a second stock run in the same session (`compare.py --max-drift 15`: max 12.0% emulator,
14.2% USB). Dirs: emulator `bench/results/stock-adb/20261221-031553` + `…/20261221-032611`; USB `bench/results/stock-adb-usb-a04/20261221-032652`
+ `…/20261221-033139`; raw floors `bench/results/phase1-signoff/20261221-031440-emulator-floor`, `…/20261221-035946-usb-a04-floor`.

| Workload | stock emulator, median ms | raw floor emulator | stock usb-a04, median ms | raw floor usb-a04 |
|---|---:|---:|---:|---:|
| `adb version` | 11.6–11.7 | — | 12.0–13.9 | — |
| `adb devices` | 12.1–12.3 | 0.15 (`host:devices`) | 12.4–14.0 | 0.20 |
| `adb shell true` | 16.1–16.2 | 3.51 (`shell,v2:true`) | 39.6–42.2 | 25.45 |
| `adb shell getprop X` | 18.0–18.3 | 5.28 | 55.6–60.6 | 41.58 |
| `adb shell pm list packages` | 26.0–27.1 | 2.52 (`abb_exec`) | 102.2–104.3 | 15.66 |
| 50× `adb shell getprop`, sequential | 939.7–992.2 | 123.2 (one shell) · 180.9 (persistent sh) | 2816.1–3070.0 | 1012.5 · 1160.6 |
| push / pull 100 MiB | 181–193 / 416–446 | link bound | 3067–3072 / 3779–3799 | link bound |
| push 1000 × 4 KiB | 199–200 | — | 2527–2531 | — |
| `exec-out screencap -p` | 579–628 | device PNG encode | 827–850 | device PNG encode |
| `exec-out uiautomator dump` | 2067–2076 | device JVM start + dump | 3165–3188 | device JVM start + dump |

Section 1 claims, re-checked (verdict rule as in the audit: the claim, at its stated precision, must overlap the same-session range):

| Section 1 claim | then | now [M] | verdict |
|---|---:|---:|---|
| raw `host:devices` | 0.38 | 0.15 | refuted as stated (faster now) |
| raw `shell,v2:true` | 5.4 | 3.51 | refuted as stated (faster now) |
| raw `shell,v2:getprop` | 6.9 | 5.28 | refuted as stated (faster now) |
| raw `abb_exec` pm list | 3.4 | 2.52 | refuted as stated (faster now) |
| 50× getprop in one shell | 120.8 | 123.2 | confirmed |
| persistent sh, 50 round trips | 194 | 180.9 | refuted as stated (faster now) |
| client overhead ~15 ms per call | ~15 | 12.6 (stock 16.1 − raw 3.51) | refuted: ~12.6 ms. Measured saving per native call (stock − adb2): 9.3–11.2 ms emulator, 7.4–12.1 ms usb-a04 [M] (`bench/results/phase1-signoff/AUDIT.md:150`; the "about 12 ms" claim is REFUTED there). On USB the device round trip dominates: raw `shell,v2:true` is 16.28 ms on the A32 [M] (`bench/results/perf-audit-a32/AUDIT-A32.md:162`) against 3.51 ms on the emulator [M] (row above), so the saving is a smaller share of the call there (#28) |
| persistent client 3–4× on one shell call | 3–4× | 4.6× (16.1 / 3.51) | refuted: 4.6× |
| ~9× on `pm`-style calls via abb_exec | ~9× | 10.3–10.8× (26.0–27.1 / 2.52) | refuted: ~10.5× |
| process spawn floor 2.0 ms (empty binary) | 2.0 | not re-measured; adb2 `devices` 2.1 total bounds it at ≤ ~1.95 | consistent |

The stock baseline on this emulator is 15–25% faster than on 2026-12-20. The cause is not isolated [E]: a different emulator
instance and different host load are the likely factors. Even within this one boot, stock `shell true` ranged 16.1–22.0 ms across
runs (22.0 in a run made at higher load, `stock-adb/20261221-025131`, INVALID for its session), so the headline baseline is the
fast end. What adb2's native CLI saves per call [M]: 9–11 ms on the emulator, 7–12 ms on usb-a04.

## 2. x100 per workload class — Baseline [M]; Target and ratio [E] until an adb-bench run promotes them

| Class | Baseline [M] | Target [E] | Ratio [E] | x100? | Ceiling and why | Measured 2026-12-21 [M] (`bench/results/phase1-signoff/AUDIT.md`) |
|---|---:|---:|---:|---|---|---|
| A. Host query via CLI (`adb2 devices`) | 14.9 | ~2.5 | ~6× | **No** | Process spawn floor 2.0 ms [M] | 2.1 ms emulator (5.75–5.82×), 2.1 ms usb-a04 (5.92–6.68×): **met** |
| A'. Host query via daemon/lib/MCP, warm cache | 14.9 | ≤0.1 (memory lookup fed by `track-devices`) | ≥100× | **Yes, warm path only** | Raw socket round trip is 0.38 [M]; beyond that, cache | 0.0053 ms p50 warm `serve` cache, emulator (`spike-m1m2/signoff-emulator-20261221-035220`): **met** (work avoided) |
| B. Single device cmd, cold CLI | 20.6 | ~7 | ~3× | **No** | spawn 2.0 + raw shell 5.4 [M] | 6.8 ms emulator (2.36–2.37×): **met**; 30.3 ms usb-a04 (1.31–1.39×), device floor 25.45 |
| B'. Single device cmd, warm daemon + `adb2-agent` (no fork) | 20.6 | ~1–2 | 10–20× | **No** | Transport round trip (to be measured with the agent echo) | agent getprop 0.94 ms p50: met; agent exec / shell v2 `true` 3.5 ms: missed (device fork) |
| C. Agent loop, 50 small ops | 1140.7 | ≤11 (one round trip, ops in-process in `adb2-agent`) | ~100× | **Target** | Batched shell is still 120.8 [M] because of forks; needs a fork-free agent | CLI 449.8 emulator (2.09–2.21×), 2476.8 usb-a04: **missed** (50 processes × device fork); serve: 1000 getprop in one request 3.44 ms |
| D. `pm`/`cmd`/`settings`/`am` | 30.1 | ~3.5 | ~9× | **No** | abb_exec 3.4 [M] | 11.5 emulator (2.25–2.35×), 88.8 usb-a04 (1.15–1.17×): **missed** (no abb_exec yet; floor 2.52 / 15.66) |
| E. Bulk push/pull, new data | 200 / 428 per 100 MiB | ~same | 1–2× | **No** | Link/flash bound [M]+[C] | passthrough 0.99–1.07× emulator, 0.99–1.00× usb-a04: as expected |
| E'. Re-sync, unchanged tree | full copy | hash-diff | work avoided | **Yes, reported as "skipped"** | Device-side hashing via `adb2-agent` | not measured (phase 3) |
| F. 1000 × 4 KiB files | 215.3 | ≤40 | ~5× | **No** | single tar/zstd stream into the agent | 198.6 emulator, 2524.6 usb-a04 (passthrough, 1.00×): **missed** (not implemented, phase 3) |
| G. Screenshot | 595.1 | ~100–150 single; ≤33 per frame streamed | ~4–6× single, ~18× per frame | **No** | 63–69 ms raw capture on device [M] | 541.1 emulator (A/B 1.02×), 826.8 usb-a04 (1.00–1.03×): **missed** (device PNG encode, phase 4) |
| H. UI tree dump | 2104–2723 | ~50–150 (persistent UiAutomation, needs a prototype) | ~18–50× | **No (likely)** | Dump cost without JVM start is unknown: measure it in phase 4 | 2086.6 emulator, 3174.2 usb-a04 (1.00×): **missed** (device JVM start, phase 4) |

**Honest summary.** On this emulator, x100 is reachable only where calls are batched into one fork-free round trip (C) or answered from a warm cache (A'), plus avoided work (E'). Single cold calls are capped at about 3–9×: spawn takes 2.0 ms [M], and the device does real work per call [M]. These are the "only optimisable to this level" figures, with evidence. They are re-measured whenever the implementation lands.

Rule: no row moves to "achieved" without a saved `bench/results/<label>/` run compared against a same-session stock baseline (see `.claude/skills/adb-bench`).

## 3. Architecture (decisions: ADR-0001 architecture, ADR-0002 upstream compatibility)

```
            agents / scripts / humans
   ┌───────────────┬──────────────┬──────────────┐
   adb2 CLI       adb2 MCP server     Rust lib API
   (--json, NDJSON, exit codes)
          └──────► adb2 daemon (optional, warm) ◄──┘   unix socket, holds pools + caches
                         │
                    adb2-core (tokio)
         ┌───────────────┴────────────────┐
   Transport::Server                Transport::Direct (phase 5)
   (speaks to Google's adb server,   (own TCP for emulator/wifi,
    port 5037 by default — compat)    nusb for USB, RSA auth)
                         │
                    adb2-proto (sans-IO codecs: smart socket, apacket, sync v1/v2, shell v2)
                         │
             device: adbd  ──►  adb2-agent (Rust, /data/local/tmp, shell uid)
                                 + adb2-ui (dex via app_process: UiAutomation, screen frames)
```

Decisions and why:
- **Start as a client of the existing adb server** (`Transport::Server`). It coexists with Android Studio and every tool on 5037, and the floor table shows that the big wins come from removing client overhead, not from replacing the server. A direct transport (`Transport::Direct`, our own server) is phase 5: it is only needed for burst/delayed_ack and multi-device USB tuning, and it must not fight the stock server for USB devices.
- **Write our own codecs** (`adb2-proto`) rather than depend on `adb_client`. That crate is blocking, sync v1 only, and lacks abb_exec and delayed_ack (see `docs/research/adb-protocol.md`). Read its source as prior art, and use it as a differential-test oracle.
- **tokio** for core: many concurrent devices and streams, plus the MCP server.
- **Unimplemented subcommands pass through to stock `adb`** (ADR-0002). adb2 is a superset from day one, and Google's new commands work before we reimplement them. Passthrough runs are labelled `via: stock-adb` and benchmark at ~1×, so they can never be reported as a speedup.
- **Extension points**: an `Op` registry in adb2-core. Every helper is one `Op` with a typed request/response, and the CLI, the `--json` schema, `batch` and the MCP tools are all generated from that registry. Adding a helper means adding one module.
- **Device helper in Rust** (`adb2-agent`): targets `aarch64-linux-android` and `x86_64-linux-android`, built with NDK r28. Pushed on first use and cached by content hash. It speaks a length-prefixed binary RPC over `exec:` stdin/stdout. A **Java/dex helper** handles what needs framework APIs (UiAutomation, SurfaceControl).

## 4. Agent-facing contract

- Two modes (ADR-0003): plain mode is byte- and exit-identical to stock adb; JSON mode is opted into with a global `--json` before the subcommand, or `ADB2_JSON=1`.
- Every command takes `--json`. Streams (logcat, track-devices, frames meta) emit NDJSON. The schema is versioned and documented in `docs/agents/cli-contract.md`.
- Exit codes are stable and typed: 0 ok, 2 usage, 10 no device, 11 multiple devices / ambiguous serial, 12 unauthorized, 13 offline, 14 adb server / host-side error (added 2026-12-20), 20 command failed on device (carries the device exit code), 30 timeout. They apply in JSON mode only (confirmed 2026-12-20, ADR-0003); plain mode keeps stock exit codes.
- Nothing is interactive. Every wait has `--timeout`, and every error carries a machine code plus a human hint.
- Wait primitives instead of sleeps: `wait boot`, `wait activity <pkg/act>`, `wait idle`, `wait ui --text X`, `wait log --match RE`.
- An MCP server (`adb2 mcp`) exposes the same ops as typed tools.
- `adb2 batch` takes a JSON list of ops and runs them in one round trip where possible (class C).

## 5. Helper candidates (scheduled by phase in §6)

| # | Helper | Replaces today |
|---|---|---|
| 1 | `adb2 info --json`: model, sdk, abi, screen, density, battery, foreground activity, IME, locale in one call | 8–10 shell calls + parsing |
| 2 | `adb2 app run <apk|pkg> [--clear] [--grant-all] [--wait-launch]` | install + pm clear + N× pm grant + am start + polling |
| 3 | `adb2 app reset/stop/info <pkg>` (version, paths, perms, pid as JSON) | dumpsys parsing |
| 4 | `adb2 ui dump --json` plus `ui find/tap/type --text/--id/--desc` with a retry until visible | uiautomator dump + XML parse + bounds math + input tap |
| 5 | `adb2 screenshot out.png [--region] [--scale]` (fast path) | exec-out screencap -p (595 ms [M]) |
| 6 | `adb2 logcat --pkg X [--since-launch] [--level E] --json` with crash/ANR detection | pidof + logcat --pid + regex |
| 7 | `adb2 sync <dir> <remote>`: hash-diff, parallel, compressed | adb push of everything |
| 8 | `adb2 wait …` (boot, activity, idle, ui, log) | sleep loops |
| 9 | Multi-device fan-out: `-s all` / `--serials a,b` run in parallel with merged JSON | shell for-loops |
| 10 | `adb2 forward/reverse` managed with auto-free-port and cleanup on exit | manual port bookkeeping |
| 11 | `adb2 perf <pkg>` (meminfo, gfxinfo frames, cpu) as JSON | dumpsys text scraping |
| 12 | `adb2 record` (screenrecord) with auto-pull and stop on signal | 3-step dance |
| 13 | `adb2 input text` with unicode and escaping done right | `input text` quoting hell |
| 14 | `adb2 deeplink <uri>`, `adb2 settings get/put` batch | am start -a VIEW -d … |
| 15 | `adb2 trial <pkg/act> --push cfg:dst --until-log RE --tags T --timeout S --json`: force-stop, place files, start, wait for a logcat match, collect logcat by tag since start, thermal + battery before/after, in one call | a 20–40-call benchmark trial loop, run 8–16×/hour by a real consumer [C: that project's session, 2026-12-20] |
| 16 | `adb2 wait cool --max-temp C --timeout S --json` (thermal/battery polled on device) | sleep + `dumpsys thermalservice` polling, 5–12 min per wait (cooling is physics: the win is correctness and no host polling, not speed) |
| 17 | Device lease: `adb2 lease <serial> --ttl` shared across sessions and hosts | ad-hoc lock scripts when many agent sessions share devices |
| 19 | Global `--timeout` on every command (done, #31) plus a wedged-device latch (fail fast after one hang; open, #47) | home-made timeout wrappers around every adb call: a wedged system server never answers `shell settings` |
| 20 | `adb2 emu snapshot load/save`, `emu kill`, `emu gsm` with console auth handled (incl. Windows-side emulators from WSL2) | `adb emu …` + token plumbing |
| 21 | `adb2 dialog dismiss` (permission/ANR/system dialogs) and `screenshot --guard-dialogs` | `dumpsys window` grep + hard-coded tap coordinates + sleep |
| 22 | `adb2 app grant --keep` (re-grant after a tool reinstalls the app) | `pm grant` every 2 s for a whole test suite (300–2500 processes per run) |
| 23 | `adb2 shot --wait-frame --max-width W --out f.jpg --json`: waits for a fresh presented frame, flags all-black or unchanged frames, returns {path, width, height, black, ms} | screencap that sometimes returns black frames or lands after the next test started (~25 shots per run) |
| 24 | `adb2 ready --min-free-mb N --timeout S --json`: boot completed + free /data + unlocked screen | getprop poll loops + df parse + keyguard dismissal |
| 25 | `adb2 fresh-start <apk> --pkg P --until RE --json`: uninstall, streamed install, launch, time to first frame and to a log marker, installed size, screenshot | a manual 5-step fresh-install timing; 250–290 MB APK installs take tens of seconds |
| 18 | adb2 installed as `adb` under build tools (Flutter, Gradle) that spawn adb many times per run | every tool-spawned adb call pays stock client overhead; measure with a recorded call trace |

## 6. Phases (single source of truth for ordering; §8 moonshots map onto these)

Each phase ends **green**: tests pass, `bench/run.sh` verification passes, and its bench run is saved and compared against a same-session stock baseline.

- **Phase 0 (done)**: environment, private-port bench harness with output verification, validated baseline + floors, research, upstream watch, CLAUDE.md, skills, agents.
- **Phase 1, tracer bullet**:
  - `adb2-proto` smart-socket codec and `adb2-core` `Transport::Server`, with the `Op` registry skeleton.
  - `adb2 devices|shell|exec-out --json`, plus passthrough to stock adb for everything else.
  - Exit criterion: `adb2 shell true` ≤8 ms median on the emulator (stock 20.6 [M]), and output byte-identical to stock adb (`BENCH_VERIFY_ONLY=1` passes 14/14 via native or passthrough).
  - **Met, 2026-12-21 (#6):** 6.8 ms [M] vs stock 16.1–16.2 ms in the same session (`bench/results/adb2/20261221-032335`), 14/14 verified, 36/36 `cmp`-identical extra cases on the emulator and on usb-a04 (`bench/results/phase1-signoff/AUDIT.md`). Native `devices` and `exec-out` measured at 5.8× and 2.6× on the emulator; passthrough costs +1.87–2.40 ms per call (0.84–0.88× on `version` and `get-state`, AUDIT.md:84-85, emulator and USB [M], `bench/results/phase1-signoff/AUDIT.md`; likely adb2's own process start before it execs stock, not profiled [E]; #28), and `--timeout` that is not reached costs < 0.6 ms (#31).
- **Phase 1.5, showcase (decided by the user 2026-12-20: the benefit over stock adb must be dramatic and visible early)**:
  - M1 + M2 spike pulled forward, starting right after the native-shell tracer (#7): a resident `adb2-agent` plus `adb2 serve --stdio`,
    with M1's kill test run on the emulator **and** the USB phone (stock: 50 sequential getprop = 2989 ms on USB [M], provisional run
    `bench/results/stock-adb-usb/20261220-174529`).
  - An agent-loop demo: one scripted, realistic agent flow (device info, screenshot, UI dump, tap, wait) timed end to end, stock vs adb2, same session.
  - A showcase: a README headline table and a dashboard page generated only from saved `bench/results` runs ([M] only, misses shown with their cause).
- **Phase 2, warm path (M2 + M1 productised)**:
  - `adb2 serve --stdio` (JSON-RPC/MCP) and a daemon with the `track-devices` cache, plus `adb2 batch`.
  - An `adb2-agent` RPC spike that measures M1's kill test.
  - This phase unlocks the only x100 classes (A', C). Helpers #1, #8, #9.
- **Phase 3, sync + install**:
  - sync v1/v2 (STA2/LIS2/SND2/RCV2 with zstd/lz4), pipelined multi-file push, and streamed and multi-APK install via abb_exec.
  - Class E' hash-skip via `adb2-agent` (M6). Helpers #2, #3, #6, #7.
- **Phase 4, UI + screen (M4, M5, M10)**: the dex helper with warm UiAutomation and a MediaCodec stream. Helpers #4, #5, #11–#14.
- **Phase 5, direct transport (M9, optional)**: our own TCP/USB transport with delayed_ack/burst, re-baselined on a USB phone.
- **Routing rule (ADR-0004, 2026-12-20)**: every command and helper is faster than stock adb or it uses stock adb; helpers cover every common case, each with its stock recipe, a same-session benchmark and a verified equal result.
- **Every phase**: run `tools/upstream/watch.sh` at its start, and run the differential suite whenever platform-tools updates (ADR-0002).

## 7. Risks / open questions

- Emulator numbers ≠ USB phone numbers. Phase 1 sign-off includes a same-session stock vs adb2 run on a USB phone (the user has one available, 2026-12-20).
- **Hosts.** The main real consumer runs adb (Linux build, platform-tools 37.0.3) inside **WSL2 on Windows 11**, talking to Windows-side `emulator.exe` instances and a USB phone (reported by that project's session, 2026-12-20). So **Linux x86_64 is the first host to support after macOS**, including WSL2 quirks: the Linux client often talks to the **Windows-side adb server** via `ADB_SERVER_SOCKET=tcp:127.0.0.1:5037`, so adb2 must honour every stock server-selection input; emulators are started on the Windows side; the device list is unstable across the boundary. Native Windows is second: passthrough cannot `exec` there (spawn + wait + forward exit code and Ctrl-C), and spawn is likely costlier [E]. CI builds and tests on Linux, macOS and Windows; speed numbers for a host need a saved run on that host beside a same-session stock run.
- An `adb2-agent` running as the shell uid has limited permissions; some ops still need framework services (abb_exec, dex helper).
- Compatibility surface: which stock `adb` subcommands must be drop-in identical (flags, output) vs adb2-only?
- License: Apache-2.0. Name: `adb2`. Public at github.com/USelfLabs/adb2 (all confirmed by the user 2026-12-20; the repo is not created yet).

## 8. Moonshots: the crazy part, each with a kill test

Every moonshot starts as a spike (`prototype` skill) with **one falsifiable measurement**. If the spike misses its kill threshold, the idea is dropped or shrunk, and the data stays in `bench/results/`. All targets are [E].

| # | Moonshot | What makes it crazy | Kill test (spike must hit this or we drop it) |
|---|---|---|---|
| M1 | **Fork-free device runtime.** `adb2-agent` stays resident with one multiplexed RPC channel; props, files, stat, hashing and `/proc` reads run in-process | turns "a shell command" from ms into µs of device work | 1000 `getprop` ops in one session ≤100 ms total (stock does 50 in 1140 ms [M]) |
| M2 | **Zero-spawn agent channel.** `adb2 serve --stdio` (JSON-RPC/MCP): the agent keeps one process open, so the 2.0 ms spawn floor [M] disappears | breaks the CLI ceiling for classes A/B | warm `devices` ≤0.1 ms and warm `shell true` ≤2 ms, measured end-to-end through stdio |
| M3 | **Predictive observe.** After every action, the daemon speculatively prefetches screen, UI tree and foreground activity, so the agent's next "look" is already in memory | perceived observe latency ≈0 | `observe` after `tap` returns in ≤5 ms in ≥90% of an agent-loop replay |
| M4 | **Live UI model.** UiAutomation accessibility events in a warm dex helper keep an incremental UI tree, so `ui find "Login"` is a lookup | uiautomator dump is 2104–2723 ms [M] | warm `ui find` ≤10 ms, and the tree equals a fresh `uiautomator dump` after a 100-action fuzz |
| M5 | **Video-grade screen.** A MediaCodec H.264/HEVC stream is decoded on the host, and `screenshot` = the latest frame | 595 ms [M] → frame age | ≥30 fps sustained, and `screenshot` ≤20 ms with frame age ≤50 ms |
| M6 | **Content-addressed device cache + delta install.** Every pushed blob is stored by hash; re-install sends only the changed splits/dex | repeat deploys become near-free | re-install of an unchanged APK ≤50 ms; a 1-dex change ≤20% of the full install time |
| M7 | **Fleet mode.** `-s all`: one command fans out over N devices on one async runtime | time ≈ the slowest device, not the sum | N=1→8 emulators: wall time grows ≤1.5× while stock grows ~N× |
| M8 | **Time-travel sessions.** Every action and observation goes into a replayable NDJSON + frames trace | agent bug reports become reproducible | replaying a 50-step trace on a fresh emulator reaches the same final UI tree |
| M9 | **Own USB transport.** nusb + delayed_ack burst + 1 MiB payloads, with no Google server in the path | goes past the stock client on bulk | reach the [C] 341 MB/s burst figure (or ≥1.5× stock) on a USB 3 phone |
| M10 | **Semantic actions.** `tap "Login"` / `type @email "x"` resolve through the live UI model, with OCR as a fallback | removes coordinate math from agents | ≥95% success on a fixture app's 50-step scripted flow, with ≤1 round trip per action |

Order of attack follows §6: M2 + M1 spike in phase 1.5 (pulled forward 2026-12-20), productised in phase 2, M6 in phase 3, M4/M5/M10 in phase 4, M9 in phase 5. M3, M7 and M8 slot in by user priority.
