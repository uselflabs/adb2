# Phase 1 sign-off perf audit (#6): adb2 at origin/main 268794a

perf-auditor, 2026-12-21, session 01Fmt95Bv4SPvXtVJ9DCuSef. Goal: try to falsify every speedup claim in README, the showcase,
the site and PLAN sections 1, 2 and 6. All numbers are [M], measured in this session; ratios are stock median / adb2 median.
Where two stock runs bracket an adb2 run the ratio is given as the range against both.

## Setup

- Host: Apple M2 Pro, shared with other agents' emulators (consoles 5566, 5572; one ran at ~570% CPU). Stock adb 1.0.41 / 37.0.0
  (sha256 5759ea07...). adb2: `cargo build --release -p adb2-cli -j 2` from a clean worktree at 268794a
  (`target/release/adb2`, sha256 ae740ae7..., profile `release`: lto fat, codegen-units 1, stripped). No debug build was timed.
- Emulator: own AVD instance Pixel_10_b (Android 17, arm64), console 5574, `-read-only -no-snapshot-save -no-window -no-audio -no-boot-anim`,
  private server 5157 started with `ADB_USB=0`; first run 5 min after `sys.boot_completed=1`. Transport: **emulator TCP**.
- Phone: `usb-a04` (Galaxy A04-class, Android 14) on the existing private server 5146, **USB 2.0 (480 Mb/s)**. Writes only under
  `/data/local/tmp/adb2-bench`, removed by `bench/run.sh` at the end (checked: absent after the runs). Serial replaced by `usb-a04`
  in every committed file; no property values are committed (byte counts only).
- Load gate (`scripts/gate.sh`): every step starts only with no rustc, no hyperfine (anyone's), nothing listening on 5037,
  load1 below the threshold (5 for the first session, 4 afterwards) and, for USB, the phone `device` on 5146. Host load was
  sampled every 5 s for the whole audit (`host-load.log`). A run is invalid if load1 reaches 6 during it.

## Runs

| dir | role | session | in-run load1 start / max | status |
|---|---|---|---|---|
| `stock-adb/20261221-025131` | stock | signoff-emu-20261221-025131 | 3.50 / 4.01 | INVALID (drift run invalid) |
| `adb2/20261221-025219` | adb2 | same | 4.01 / 5.71 | INVALID (no valid drift run) |
| `stock-adb/20261221-025558` | stock | same | 4.99 / 8.06 | INVALID (load; drift +37% pull, +29.5% push, +27% batch50) |
| `verify-adb2-signoff/20261221-030849` | adb2 verify only | - | 4.01 | **14/14 PASS** (`BENCH_VERIFY_ONLY=1`) |
| **`stock-adb/20261221-031553`** | stock | **signoff-emu-20261221-031552** | 3.32 / 5.64 | valid |
| **`adb2/20261221-032335`** | adb2 | same | 3.96 / 5.32 | valid, 14/14 PASS |
| **`stock-adb/20261221-032611`** | stock | same | 2.80 / 4.02 | valid; drift vs 031553 max 12.0% (dumpsys), `compare/emulator-stock1-vs-stock2-drift.md` exit 0 |
| **`stock-adb-usb-a04/20261221-032652`** | stock | **signoff-a04-20261221-032651** | 3.94 / 4.23 | valid |
| **`adb2-usb-a04/20261221-032918`** | adb2 | same | 2.18 / 3.78 | valid, 14/14 PASS |
| **`stock-adb-usb-a04/20261221-033139`** | stock | same | 3.64 / 3.64 | valid; drift max 14.2% (h_version), exit 0 |
| `phase1-signoff/20261221-030856-emulator-extra` | probe | - | 4.09 / 5.98 | superseded (see exec-out 16 MiB below) |
| `phase1-signoff/20261221-034457-emulator-extra` | probe | - | 2.73 / 5.04 | valid |
| `phase1-signoff/20261221-033406-usb-a04-extra` | probe | - | 2.94 / 3.07 | valid |
| `phase1-signoff/20261221-034312-emulator-ab-stream` | probe | - | 1.62 / 2.62 | valid |
| `phase1-signoff/20261221-031440-emulator-floor`, `20261221-035946-usb-a04-floor` | raw-protocol floor | - | <4 / 3.74 | valid |
| `spike-m1m2/signoff-emulator-20261221-035220` | serve + agent spike | - | 2.93 / 3.58 | VALID (all three stock drift gates <= 1%) |

No sd/mean above 25% in the headline runs except `d_push_100m` in stock `032611` (29%, flagged by the showcase).

## Byte checks (beyond run.sh)

`*-extra/cmp.txt`: 18 commands, each plain and with `--timeout 60000`, compared with `cmp` on stdout and stderr plus the exit
code: `devices`, `devices -l`, `shell true`, a nonce echo (so cached or skipped work cannot pass), getprop, `exit 3`, stderr +
`exit 5`, no trailing newline, `pm list packages`, 2.7 MB `seq`, `exec-out` true / nonce / CRLF / 2.7 MB / 1 MiB binary /
`exit 3`, `version`, `get-state`. **36/36 identical on the emulator and 36/36 on usb-a04.** `via` was `native` for every
devices / shell / exec-out case and `stock-adb` for version / get-state.

## Standard set (bench/run.sh), ratios vs both bracketing stock runs

| workload | via | emu stock1 / stock2 | emu adb2 | emu ratio | usb-a04 stock1 / stock2 | usb-a04 adb2 | usb-a04 ratio |
|---|---|---:|---:|---:|---:|---:|---:|
| `devices` | native | 12.3 / 12.1 | 2.1 | 5.75-5.82x | 14.0 / 12.4 | 2.1 | 5.92-6.68x |
| `exec-out true` | native | 16.0 / 15.8 | 6.1 | 2.58-2.62x | 39.2 / 42.5 | 31.8 | 1.23-1.34x |
| `shell true` | native | 16.2 / 16.1 | 6.8 | 2.36-2.37x | 39.6 / 42.2 | 30.3 | 1.31-1.39x |
| `shell getprop X` | native | 18.3 / 18.0 | 9.4 | 1.91-1.95x | 55.6 / 60.6 | 49.1 | 1.13-1.23x |
| 50x `shell getprop`, sequential | native | 992.2 / 939.7 | 449.8 | 2.09-2.21x | 2816.1 / 3070.0 | 2476.8 | 1.14-1.24x |
| `shell pm list packages` | native | 27.1 / 26.0 | 11.5 | 2.25-2.35x | 104.3 / 102.2 | 88.8 | 1.15-1.17x |
| `shell dumpsys window windows` | native | 25.2 / 28.2 | 13.4 | 1.88-2.10x | 116.3 / 119.2 | 105.4 | 1.10-1.13x |
| 50x getprop in one shell | native | 130.0 / 127.9 | 118.8 | 1.08-1.09x | 1046.7 / 1043.8 | 1020.1 | 1.02-1.03x |
| `exec-out screencap -p` | native | 578.7 / 627.7 | 541.1 | 1.07-1.16x (A/B: 1.02x) | 849.6 / 827.1 | 826.8 | 1.00-1.03x |
| `exec-out uiautomator dump` | native | 2076.4 / 2066.6 | 2086.6 | 0.99-1.00x | 3188.1 / 3165.2 | 3174.2 | 1.00x |
| `version` | passthrough | 11.6 / 11.7 | 13.6 | 0.86x | 13.9 / 12.0 | 13.6 | 0.88-1.03x |
| push 100 MiB | passthrough | 193.3 / 181.3 | 182.7 | 0.99-1.06x | 3066.9 / 3072.4 | 3064.0 | 1.00x |
| pull 100 MiB | passthrough | 416.1 / 445.7 | 418.0 | 1.00-1.07x | 3778.9 / 3798.7 | 3825.2 | 0.99x |
| push 1000 x 4 KiB | passthrough | 200.1 / 198.9 | 198.6 | 1.00-1.01x | 2526.6 / 2530.5 | 2524.6 | 1.00x |

Phase 1 exit criterion, `adb2 shell true` <= 8 ms median on the emulator: **6.8 ms [M]** (sd 0.6, n=30); interleaved probe
6.51 ms (n=120) and, under more load, 6.29 ms. Met, so no samply profile is needed. Where the 6.8 ms goes, from the same-session
floor probe: raw `shell,v2:true` 3.51 ms + process spawn and `host:devices` ~2.1 ms (adb2 `devices`) leaves ~1.2 ms, likely [E]
the `host:features` gate and the second connection (not profiled).

## Interleaved probes (`*-extra`: 8 rounds, order rotated, stock / adb2 / adb2 --timeout 60000 per round)

| case | emu stock | emu adb2 | emu ratio | emu --timeout delta | usb stock | usb adb2 | usb ratio | usb --timeout delta |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `devices` (native) | 13.35 | 2.58 | 5.18x | -0.02 | 12.76 | 2.44 | 5.22x | -0.04 |
| `exec-out true` (native) | 17.40 | 6.23 | 2.79x | -0.06 | 42.14 | 30.01 | 1.40x | +0.44 |
| `shell true` (native) | 17.68 | 6.51 | 2.72x | -0.00 | 41.40 | 29.44 | 1.41x | -0.06 |
| `exec-out` 16 MiB (native) | 676.60 | 667.11 | 1.01x | -18.87 | 1382.53 | 1369.63 | 1.01x | +0.38 |
| `version` (passthrough) | 12.59 | 14.99 | 0.84x | +0.02 | 12.10 | 14.20 | 0.85x | +0.07 |
| `get-state` (passthrough) | 13.40 | 15.27 | 0.88x | +0.54 | 12.47 | 14.74 | 0.85x | -0.13 |

Pooled medians in ms over n=120 (emulator) / n=80 (USB); per-round ranges are in each `SUMMARY.md`. No non-zero exit code.

- **Native `exec-out` and `devices` (the showcase still showed passthrough-era 0.89-0.92x):** now native and faster, 2.6-2.8x and
  5.2-5.8x on the emulator, 1.2-1.4x and 5.2-6.7x on usb-a04.
- **Passthrough overhead (#28):** +2.1 to +2.4 ms per call (0.84-0.88x), emulator and USB alike. Likely cause [E]: adb2 starts,
  decides the command is not native, and execs stock adb, so one extra process image load. Still open; it is not a speedup and is labelled so.
- **`--timeout` set but not reached (#31):** native path -0.09 to +0.44 ms; passthrough (spawn + wait instead of exec) -0.13 to
  +0.54 ms. Every delta is inside the per-round median ranges (which span 1-3 ms), so the cost is below what this host resolves:
  **< 0.6 ms**.
- **exec-out 16 MiB 0.90x (first extra run, load1 up to 5.98) did not reproduce:** quiet-host alternating A/B (40 pairs, random
  order, `20261221-034312-emulator-ab-stream`) gives 652.6 vs 641.3 ms = 1.02x, adb2 faster in 33/40 pairs; the quiet re-run of
  the extra probe gives 1.01x. Byte output was identical (1 MiB and 2.7 MB cmp cases).

## Verdicts

**Rule (applied to every row).** The *measured range* of a ratio is the min-max over every valid same-session measurement of it:
the standard set against both bracketing stock runs, the interleaved probe (`20261221-034457-emulator-extra`,
`20261221-033406-usb-a04-extra`) and the alternating A/B (`20261221-034312-emulator-ab-stream`) where they cover the workload.
A claim is **CONFIRMED** if its value, at the precision it was stated (2.7x = [2.65, 2.75)), overlaps the measured range, and
**REFUTED** otherwise, in either direction (an understated claim is refuted too). A PLAN target is **MISSED** if the adb2 median is
above it, with the cause. **NOT RE-MEASURED** = out of this audit's reach, reason given. Causes marked [E] are not profiled.

Measured ranges used: emulator `devices` 5.18-5.82x, `exec-out true` 2.42-2.79x, `shell true` 2.36-2.72x, getprop 1.91-1.95x,
50x sequential 2.09-2.21x, 50x one shell 1.08-1.09x, pm list 2.25-2.35x, screencap 1.02-1.16x, uidump 0.99-1.00x, version 0.84-0.86x,
push 0.99-1.06x, pull 1.00-1.07x, 1000x4K 1.00-1.01x; usb-a04 `devices` 5.22-6.68x, `exec-out true` 1.23-1.40x, `shell true`
1.31-1.41x, getprop 1.13-1.23x, 50x sequential 1.14-1.24x, 50x one shell 1.02-1.03x, pm list 1.15-1.17x, screencap 1.00-1.03x,
uidump 1.00x, version 0.85-1.03x, push 1.00x, pull 0.99x, 1000x4K 1.00x.

| claim (where) | claimed | measured range / value now | verdict |
|---|---|---|---|
| Phase 1 exit: `shell true` <= 8 ms on emulator (PLAN 6) | <= 8 ms | 6.8 ms (interleaved 6.51) | **CONFIRMED** |
| Phase 1 exit: `BENCH_VERIFY_ONLY=1` 14/14 (PLAN 6) | 14/14 | 14/14 (+ 14/14 in both timed adb2 runs) | **CONFIRMED** |
| Output byte-identical to stock (PLAN 6) | identical | 36/36 cmp on each device | **CONFIRMED** |
| `devices`, emulator (old showcase) | 0.89x passthrough | native, 5.18-5.82x | **REFUTED** (stale: now native) |
| `devices`, usb-a04 (old showcase) | 6.3x | 5.22-6.68x | **CONFIRMED** |
| `exec-out true`, emulator (old showcase) | 0.91x passthrough | native, 2.42-2.79x | **REFUTED** (stale: now native) |
| `exec-out true`, usb-a04 (old showcase) | 1.5x | 1.23-1.40x | **REFUTED** |
| `shell true`, emulator (old showcase, site) | 2.7x (7.5 vs 19.8 ms) | 2.36-2.72x (6.8 vs 16.1 ms) | **CONFIRMED** |
| `shell true`, usb-a04 (old showcase) | 1.4x | 1.31-1.41x | **CONFIRMED** |
| `shell getprop`, emulator / usb-a04 (old showcase) | 2.1x / 1.3x | 1.91-1.95x / 1.13-1.23x | **REFUTED** / **REFUTED** |
| 50x sequential getprop, emulator / usb-a04 | 2.4x / 1.3x | 2.09-2.21x / 1.14-1.24x | **REFUTED** / **REFUTED** |
| 50x getprop in one shell, emulator / usb-a04 | 1.1x / 1.0x | 1.08-1.09x / 1.02-1.03x | **CONFIRMED** / **CONFIRMED** |
| `pm list packages`, emulator / usb-a04 | 2.0x / 1.2x | 2.25-2.35x / 1.15-1.17x | **REFUTED** (understated) / **CONFIRMED** |
| `exec-out screencap -p`, emulator (old showcase) | 1.01x passthrough | native, 1.02-1.16x | **REFUTED** (stale: now native) |
| `exec-out screencap -p`, usb-a04 | 1.0x | 1.00-1.03x | **CONFIRMED** |
| `exec-out screencap -p`, emulator (regenerated showcase) | 1.2x | 1.02-1.16x; drift-robust A/B 1.02x | overlaps only at the edge: shipped with an inline caveat (MISSED.md); read it as ~1.02x |
| `uiautomator dump`, emulator / usb-a04 | 1.0x / 1.0x | 0.99-1.00x / 1.00x | **CONFIRMED** / **CONFIRMED** |
| `version` passthrough, emulator / usb-a04 (#28) | 0.85x / 0.88x | 0.84-0.86x / 0.85-1.03x | **CONFIRMED** / **CONFIRMED** (a cost: +2.1-2.4 ms) |
| push / pull / 1000x4K passthrough, emulator | 1.08x / 0.95x / 1.03x | 0.99-1.06x / 1.00-1.07x / 1.00-1.01x | **REFUTED** as stated (all three are ~1.0x noise of a passthrough) |
| push / pull / 1000x4K passthrough, usb-a04 | 1.00x / 1.11x / 1.00x | 1.00x / 0.99x / 1.00x | **CONFIRMED** / **REFUTED** (0.99x) / **CONFIRMED** |
| `--timeout` costs nothing when not reached (#31) | ~0 | -0.13 to +0.54 ms, inside per-round spread | **CONFIRMED** (< 0.6 ms) |
| Class A target ~2.5 ms CLI `devices` (PLAN 2) | ~2.5 ms | 2.1 / 2.1 ms | **CONFIRMED** (met) |
| Class B target ~7 ms cold CLI (PLAN 2) | ~7 ms | 6.8 ms emulator; 30.3 ms usb-a04 | **CONFIRMED** emulator; usb-a04 **MISSED**: raw `shell,v2:true` alone is 25.45 ms there |
| Class C target <= 11 ms (PLAN 2) | <= 11 | 449.8 / 2476.8 ms via CLI | **MISSED**: 50 processes x device fork; needs one round trip to a fork-free agent (phase 2). Spike: 1000 getprop in one request 3.44 ms |
| Class D target ~3.5 ms (PLAN 2) | ~3.5 | 11.5 / 88.8 ms | **MISSED**: still `sh` + `cmd` fork; abb_exec not implemented (raw floor 2.52 / 15.66 ms) |
| Class F target <= 40 ms (PLAN 2) | <= 40 | 198.6 / 2524.6 ms (passthrough) | **MISSED**: tar/zstd stream not implemented (phase 3) |
| Class G target 100-150 ms (PLAN 2) | 100-150 | 541.1 / 826.8 ms | **MISSED**: device PNG encode (PLAN 1 device-side timing); phase 4 |
| Class H target 50-150 ms (PLAN 2) | 50-150 | 2086.6 / 3174.2 ms | **MISSED**: uiautomator JVM start + dump on the device; phase 4 |
| Class A' warm `devices` <= 0.1 ms (PLAN 2, M2) | <= 0.1 ms | 0.0053 ms p50 (serve, emulator) | **CONFIRMED** (cache lookup, work avoided) |
| Class B' warm single cmd 1-2 ms (PLAN 2) | 1-2 ms | agent getprop 0.94 ms; agent exec `true` 3.52 ms, shell v2 `true` 3.49 ms | getprop **CONFIRMED**; forked commands **MISSED** (device fork ~3.5 ms) |
| Warm session, all props, 6x vs a stock process, emulator (README) | 6x | 3.44 vs 20.4 ms = 5.9x | **CONFIRMED** |
| New process each time slightly slower than stock, emulator (README) | 22.3 vs 20.7 ms | 22.67 vs 20.30-20.50 ms | **CONFIRMED** |
| Per lookup 3-6 us; `devices` cache 5 us; `shell true` floor 3.5 ms, emulator (README) | - | 3.4 us; 5.3 us; 3.49 ms | **CONFIRMED** |
| Client overhead "about 12 ms emulator, about 18 ms USB" (site) | 12 / 18 ms | stock - adb2: 9.3-11.2 ms emulator, 7.4-12.1 ms usb-a04 | **REFUTED** (the 18 ms came from the S24-class phone, not re-run); site text updated |
| PLAN 1 floors and ratios | see PLAN 1.1 | raw floors 0.15 / 3.51 / 5.28 / 2.52 / 123.2 / 180.9 ms; overhead 12.6 ms; 4.6x and ~10.5x | details and per-row verdicts in PLAN 1.1 (mostly refuted as stated: faster today) |
| PLAN 1 spawn floor 2.0 ms | 2.0 ms | not re-measured (empty binary); adb2 `devices` 2.1 ms total bounds it at <= ~1.95 ms | consistent, NOT RE-MEASURED directly |
| USB serve figures: 13.9 vs 63 vs 82 ms (4.5-5.9x), cold 0.36x, phone floor 35 ms (README, site) | - | - | NOT RE-MEASURED: would deploy the agent outside `/data/local/tmp/adb2-bench` on the phone (write scope) |
| Warm-dump 1.9x and cold 0.67x, emulator (README, site) | - | - | NOT RE-MEASURED: audit-specific probes of perf-audit-pr24, not rerun |
| S24-class `usb` column of the showcase | - | - | NOT RE-MEASURED: phone not attached; those rows are still passthrough-era binaries and stay as history |

Unprofiled causes [E]: the passthrough cost (+2.1-2.4 ms) is attributed to adb2's own process start plus the exec of stock adb,
which is consistent with adb2 `devices` costing 2.1 ms in total, but was not profiled. The ~1.2 ms between adb2 `shell true`
(6.8 ms) and raw shell (3.51) + adb2's total `devices` cost (2.1 ms) is attributed to the `host:features` gate and the second
server connection, also not profiled.

## Interference check (added after the coordinator's notice)

The compat auditor ran `adb connect 127.0.0.1:5573` / `disconnect` against this audit's server (5157), and briefly ran a server
without `ADB_USB=0`. Evidence from the shared adb server log (`$TMPDIR/adb.501.log`, per-PID, ms timestamps):
- On this audit's server (PID 80762) the only `127.0.0.1:5573` event is at **02:43:21**, 8 minutes before the first timed run
  (02:51:31) and before boot settle. No other transport was added or removed on 80762 until its shutdown at 04:09:34 except
  `emulator-5566` dropping at 03:12:06 (its owner stopped it), which falls between the first extra probe and the headline
  emulator session and touches no headline run. `devices` byte counts in `cmp.txt` (89 B with three emulators, 68 B with two)
  match the emulator list alone.
- USB: the phone's server on 5146 logged **no** USB disconnect or `LibUsbConnection` event at any time on 12-21. The last ones
  were on 12-20 at 23:07, so no other server took the phone during any USB run. Other servers that started during the USB windows
  (03:27:09-03:27:27, 03:38:04-03:39:29) logged only their version banner (two failed to listen), and nothing listened on 5037 in any
  5 s sample (`host-load.log`). Every USB workload verified 14/14 with zero non-zero hyperfine exit codes.
Verdict: no run is affected; nothing is marked INVALID for this.

**Commit measured:** 268794a. `main` has since moved to c77906f (route table #85, `--adb2-version` #83), which this audit did not build or time.

## What breaks in the showcase itself

1. `bench/showcase.py` pairs an adb2 run with **one** stock run of the session, the nearest. Emulator screencap came out 1.2x
   against stock2 (627.7 ms), while stock1 (578.7) gives 1.07x and an alternating A/B gives 1.02x. Both stock runs passed the
   15% drift gate (+8.5%), so gating on drift alone (#28 item 1) would not catch it. Proposal: show the range against every
   valid stock run of the session, or the conservative end. Until then, AUDIT tables here are the reference.
2. The site template hard-codes numbers outside the generated table ("2.7x", "55.7 vs 38.2 ms", "about 12 / 18 ms"). They have been
   updated to this audit's values; they should move into `showcase.json`.
3. Until 1 is fixed, the emulator screencap row carries an inline caveat (from `adb2/20261221-032335/MISSED.md`) saying the
   drift-robust ratio is 1.02x.

## Reproduce

`scripts/chain-emu2.sh` (emulator triple), `scripts/chain-usb.sh` (USB triple + extra), `bench/probes/signoff/extra.sh`,
`bench/probes/signoff/ab_stream.py`, `bench/probes/floor_probe.py`, `bench/probes/spike_m1m2.sh`. Gate and sampler: `scripts/`
(copy them into `$SCRATCH`, a private scratch dir, and run from the repo root; `chain-usb.sh` reads the phone serial from `$SCRATCH/usb.serial`).
