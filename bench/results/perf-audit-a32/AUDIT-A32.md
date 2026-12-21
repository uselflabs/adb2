# Perf audit, usb-a32: new USB phone baseline, adb2 at origin/main 72ac435

perf-auditor, 2026-12-21, session 01Fmt95Bv4SPvXtVJ9DCuSef. Every number is [M], measured in this session, unless it is tagged
otherwise. Ratios are stock median / adb2 median, taken from `bench/compare.py` or the probe summarisers, never computed by hand.
The device `usb-a32` is a Galaxy A32-class phone: Android 13, arm64, 8 cores, on **USB 2.0 (480 Mb/s)** (`usb-link: 480 Mb/s` in
every `env.txt`). The phone was held by the existing private adb server on port 5146 (PID unchanged and `transport_id:3` before and
after every step), and its serial is replaced by `usb-a32` in every committed file. No model string or property value is committed:
byte counts only. **This is a new baseline: do not mix it with `usb` (S24 Ultra) or `usb-a04`.**

The app team of LeziBook (a real consumer) uses this phone model and reports that screenshots, APK install and `flutter test -d` are slow.
This audit covers the standard set plus a screenshot probe and its floors (for #74). APK install and `flutter test` were **not**
measured, because this audit was not allowed to install anything.

## Setup

- Host: Apple M2 Pro. Stock adb 1.0.41 / 37.0.0 (sha256 5759ea07...). adb2 was built with `cargo build --release -p adb2-cli -j 2` from a clean
  worktree at origin/main 72ac435 (`target/release/adb2`, sha256 f7792de5..., profile `release`: lto fat, codegen-units 1, stripped).
  No debug build was timed.
- The device had been up for 42 days (`uptime` in `env.txt`), so it was long settled. `stay_on_while_plugged_in` was 7 (read, not changed),
  so the screen stayed on without any input injection. Screen state was checked before and after every step (`host-logs/chain*.log`):
  `mWakefulness=Awake`, `isKeyguardShowing=false`. Both screencap probes record focus
  `Settings$UsbDetailsActivity` before and after.
- Device writes went only to `/data/local/tmp/adb2-bench`, which was removed at the end. `ls -la /data/local/tmp` after the audit was identical
  to the pre-run listing, excluding `.` and `..`. Nothing was installed, uninstalled or changed.
- Gates: `scripts/gate.sh` for chain 1, then `scripts/gate2.sh`. Each step starts only with no rustc, no hyperfine, load1 < 5, and the
  phone `device` on 5146 with `transport_id:3`. Host load was sampled every 5 s (`host-logs/load.log`). From 09:40, rustc was also
  sampled every 1 s (`host-logs/rwatch.log`). Per-workload windows were checked with `scripts/windows.py`, using hyperfine JSON mtimes.

## Host conditions (read this first)

The host was shared and busy.
- Another session's cargo build ran rustc in bursts every 1-3 minutes for the whole audit.
- load1 reached 6-10 several times.
- From 09:44:14, a stray adb server on **5037** ran. Its environment shows it was started by another Claude session without `ADB_USB=0`.
  The auditor left it alone, and it may still be running. It never took the phone: `transport_id:3` on 5146 was unchanged in every check.
  Chain 1's gate treated 5037 as blocking, so `gate2.sh` records it and checks the phone's transport instead.
  **This is a deviation from the A04 and sign-off audits**, where a 5037 listener disqualified a run. Every headline number from
  triple 2 on was taken with that listener up. Evidence that it did not matter: the phone's transport never changed, and the
  stock-vs-stock drift of triple 2 is 8.5% max.
- The 5146 server was (re)started at 09:13:13, before the first measurement, by someone other than this auditor. Its PID was then
  constant.

**Rule, applied per workload.** It was chosen after triple 1 and triple 2 had been seen, because another session's rustc hit some
windows but not others, so it is a post-hoc rule, as in the A04 audit. A number is used only if its hyperfine window in **all three**
runs of a triple saw no rustc, load1 stayed < 5 and sd/mean was <= 25%. It is applied to triples 2 and 3 alike. A triple must also pass
`compare.py --max-drift 15` (stock vs stock, exit 0). Workloads that no triple passed come from the gated interleaved probe. That probe
discards and repeats any round whose window saw rustc or load1 >= 5: 5 rounds were kept and 11 discarded (`rounds.txt`).

## Runs

| dir | role | session | in-run load1 max / rustc | status |
|---|---|---|---|---|
| `verify-adb2-usb-a32/20261221-091853` | `BENCH_VERIFY_ONLY=1` | - | 3.05 / none | **14/14 PASS** |
| `stock-adb-usb-a32/20261221-091917` | stock1 | audit-a32-20261221-091752 | 2.62 / 2 samples (push_100m window) | INVALID |
| `adb2-usb-a32/20261221-092129` | adb2 | same | 3.85 / none | INVALID (triple drift) |
| `stock-adb-usb-a32/20261221-092337` | stock2 | same | 4.09 / 1 sample at the end | INVALID: drift vs stock1 on d_dumpsys_window -15.7%, exit 1 |
| **`stock-adb-usb-a32/20261221-095552`** | **stock1** | **audit-a32-20261221-095251** | 3.56 / none | **valid** |
| **`adb2-usb-a32/20261221-095903`** | **adb2** | same | 4.91 / 1 s each in x50, batch50, push_100m | **valid except those three (from the gated probe); 14/14 PASS** |
| **`stock-adb-usb-a32/20261221-100108`** | **stock2** | same | 5.91 / 14 s in batch50, push_100m, pull_100m | **valid except batch50, push, pull, 1000x4K (load 5.04)**. Drift vs stock1: max 8.5%, exit 0 |
| `stock-adb-usb-a32/20261221-100553` | stock1 | audit-a32-20261221-100552 | 7.13 / 8 s | drift gate passed (exit 0); per-window rule below |
| `adb2-usb-a32/20261221-100833` | adb2 | same | 7.38 / 11 s | per-window rule below |
| `stock-adb-usb-a32/20261221-101411` | stock2 | same | 4.39 / 3 s | per-window rule below |

Triple 3 under the per-window rule. **Clean in all three runs:** `version`, `devices`, getprop, `exec-out true`, pm list; these are used as
cross-checks below. **Failing:** `shell true` (stock1 load 7.13), x50 (stock1 rustc, load 6.88; adb2 load 6.25), batch50 (rustc), push
100 MiB (rustc, load 7.03), pull (adb2 rustc), 1000x4K (stock1 rustc), screencap (adb2 rustc), uidump (rustc, load 6.01), dumpsys (adb2
rustc, stock2 sd 30.6%). Its three dirs carry `INVALID.md`, so the showcase (which shows the newest adb2 run) stays on triple 2. They are
not deleted, and their clean windows are reported here.
| `perf-audit-a32/20261221-092549-usb-a32-extra` | cmp + interleaved | - | 6.88 / 6 samples | cmp valid; timings loaded (indicative only); see the stall below |
| `perf-audit-a32/20261221-094336-usb-a32-screencap` | screencap probe | - | 7.41 / 2 samples | superseded (load) |
| **`perf-audit-a32/20261221-100319-usb-a32-screencap`** | screencap probe | - | 3.84 / 2 s (10:04:14-15, round 5; interleaved, both sides) | **valid** |
| **`perf-audit-a32/20261221-095252-usb-a32-floor`** | raw-protocol floor | - | 4.33 / none | **valid** |
| **`perf-audit-a32/20261221-105056-usb-a32-floors-time`** | screencap floors (`time` + calibration), launcher screen | - | 2.05 / none | **valid** |
| `perf-audit-a32/20261221-095316-usb-a32-stall` | 16 MiB stall repro | - | 5.11 / none | valid (0/120 stalls) |
| **`perf-audit-a32/20261221-101732-usb-a32-gated`** | gated interleaved | - | kept rounds: < 5 / none | **valid (5 kept rounds)** |

## Standard set: ratios against both stock runs of the headline triple (session audit-a32-20261221-095251)

Columns are stock1 `095552` / stock2 `100108`, adb2 `095903`, all in ms. The gated column comes from `20261221-101732-usb-a32-gated` (kept
rounds only, interleaved, alternating order). The extra/screencap columns come from interleaved probes.

| workload | via | stock1 / stock2 | adb2 | ratio vs stock1 / stock2 | cross-check | verdict |
|---|---|---:|---:|---:|---|---|
| `devices` | native | 12.6 / 12.9 | 2.2 | 5.67x / 5.81x | triple 3 4.75x / 4.76x; extra 5.29x (loaded) | **CONFIRMED faster: 4.75-5.81x** |
| `version` | passthrough | 11.9 / 12.1 | 13.6 | 0.88x / 0.90x | **triple 3 0.71x / 0.70x (adb2 17.2 ms, clean windows)**; extra 0.86x, adb2 per-round medians up to 27.4 ms | **CONFIRMED cost: 0.70-0.90x** (+1.5 to +5.2 ms, #28; grows under load [E]) |
| `shell true` | native | 33.8 / 33.4 | 20.1 | 1.68x / 1.66x | extra 1.71x | **CONFIRMED faster** |
| `exec-out true` | native | 36.7 / 33.5 | 21.4 | 1.71x / 1.57x | triple 3 1.57x / 1.43x; extra 1.62x | **CONFIRMED faster: 1.43-1.71x** |
| `shell getprop X` | native | 46.9 / 43.2 | 33.8 | 1.39x / 1.28x | triple 3 1.27x / 1.23x | **CONFIRMED faster: 1.23-1.39x** |
| 50x `shell getprop`, sequential | native | 2422.6 / 2418.6 | 1811.8 (rustc 1 s in window) | 1.34x / 1.33x | **gated 2435.0 vs 1848.4 = 1.32x** | **CONFIRMED faster** (1.32x clean) |
| 50x getprop in one shell | native | 758.9 / 746.3 (stock2 rustc) | 753.8 (rustc) | 1.01x / 0.99x | **gated 778.4 vs 765.4 = 1.02x** | **NO SPEEDUP** (parity, device-bound) |
| `shell pm list packages` | native | 95.7 / 95.6 | 75.5 | 1.27x / 1.27x | triple 3 1.15x / 1.24x | **CONFIRMED faster: 1.15-1.27x** |
| `shell dumpsys window windows` | native | 70.6 / 75.7 | 65.9 (sd 46.9%) | 1.07x / 1.15x | gated 78.5 vs 66.8 = 1.18x (stock sd 30%, adb2 23%; per-round medians 74.8-84.9 vs 60.7-69.6) | **INVALID (noise)**: sd/mean > 25% in the headline adb2 run and in the gated stock side even at n=50. Indicative only: 1.07-1.18x, adb2 faster in every gated round |
| `exec-out screencap -p` | native | 705.4 / 690.4 | 682.9 | 1.03x / 1.01x | **probe 687.3 vs 667.9 = 1.03x** (n=48 each), loaded probe 1.03x | **CONFIRMED, small: ~20 ms (1.01-1.03x)**; PNG bytes identical |
| `exec-out uiautomator dump` | native | 2534.8 / 2549.6 | 2508.7 | 1.01x / 1.02x | - | **NO SPEEDUP** (parity, device-bound) |
| push 100 MiB | passthrough | 4692.4 / 4709.7 (stock2 rustc) | 4672.6 (rustc) | 1.00x / 1.01x | **gated 4689.4 vs 4692.8 = 1.00x** | **NO SPEEDUP** (passthrough parity) |
| pull 100 MiB | passthrough | 3781.2 / 3781.3 (stock2 rustc, load 5.9) | 3790.2 | 1.00x / 1.00x | **gated 3786.2 vs 3793.4 = 1.00x** | **NO SPEEDUP** (passthrough parity) |
| push 1000 x 4 KiB | passthrough | 750.3 / 754.9 (stock2 load 5.04) | 754.4 | 0.99x / 1.00x | **gated 753.3 vs 762.6 = 0.99x** | **NO SPEEDUP** (passthrough parity) |

- `bench/compare.py --max-drift 15`, `095552` vs `100108`: exit 0, max drift 8.5% (exec_out_true). Saved in `host-logs/chain2.log` (step
  times) and reproducible from the two dirs.
- In the headline triple, sd/mean is above 25% only for adb2 `d_dumpsys_window` (46.9%). With the gated stock side at 30%, that row is INVALID (noise).
- Not used (triple 1 is INVALID; for triple 3 these windows failed the rule), and they agree in direction: triples 1 and 3 give `shell true` 1.23-1.65x, `exec-out true` 1.19-1.57x, `devices` 4.75-5.92x and x50
  1.14-1.27x. The low ends come from triple 1, where adb2 `shell true` took 25.7 ms (20.0-20.1 ms in triples 2 and 3). Their adb2 `pull_100m` came out 4065-4160 ms (0.91-0.93x). That did
  **not** reproduce in the gated quiet rounds (1.00x, both binaries 3.78-3.95 s per round). Stock showed the same 4.15 s mode once (stock2
  of triple 1), so it looks like a device or USB mode under load, not an adb2 cost. adb2 pull is a passthrough to stock adb.

## Byte checks

- `bench/run.sh` verification: 14/14 PASS in `BENCH_VERIFY_ONLY=1` and in every timed adb2 run. Push and pull are checked by sha256 and
  cmp; pm list by a sorted diff against stock.
- `20261221-092549-usb-a32-extra/cmp.txt`: 18 commands, plain and with `--timeout 60000`. stdout and stderr are compared with `cmp`, plus
  the exit code. They include a nonce echo, so skipped or cached work cannot pass, plus 2.7 MB seq and a 1 MiB binary exec-out.
  **36/36 identical.** `via` was `native` for devices, shell and exec-out, and `stock-adb` for version and get-state.
- Gated probe `verify.log`: 6/6 PASS. Push is checked by device sha256 and pull by cmp against the fixture.
- **Screenshot PNG bytes, stock vs adb2 (`20261221-100319-usb-a32-screencap/cmp.txt`):** the triple is stock, adb2, stock, back to back.
  A triple counts only when the two stock PNGs are identical. **5/5 identical** (5 tries, about 172.6 KB), and 5/5 in the earlier probe
  (7 tries, 2 skipped because the screen changed between stock captures). Only sizes and sha256 prefixes are committed, never the PNG.
  The adb2 PNG header is `89504e470d0a1a0a`.

## Screenshot (`exec-out screencap -p`) and floors, for #74

Probe `20261221-100319-usb-a32-screencap`: 8 rounds, order alternated per round, output read through a pipe (`--output=pipe`), so
neither side can skip the bytes.

| measurement | median ms | range | n |
|---|---:|---|---:|
| stock `adb exec-out screencap -p` (host wall) | **687.3** | per-round 680.1-690.7 | 48 |
| adb2 `exec-out screencap -p` (host wall) | **667.9** | per-round 661.1-672.8 | 48 |
| ratio stock/adb2 | **1.03x** | the loaded probe agrees (1.029x) | |
| device: `screencap -p >/dev/null` (capture + PNG encode, device clock via `date +%s%N`, **includes ~17 ms of `date` exec**) | 638 | 625-646 (earlier probe 636, 618-657) | 15 |
| device: `screencap >/dev/null` (raw capture, no encode, same clock) | 249 | 239-257 (earlier 252) | 15 |
| `adb exec-out cat` of the saved PNG (host wall: transfer of ~173 KB + one round trip) | **64** | 61-71 (earlier 62) | 10 |
| mksh `time screencap -p >/dev/null` (Settings screen) | 630 real (earlier probe 610) | | 1 each |

**Floors rerun with `time` (`20261221-105056-usb-a32-floors-time`, `FLOORS_ONLY=1`, n=15 each, load1 <= 2.05, no rustc).** Between 10:05
and 10:50 the foreground changed from Settings to the launcher (home screen). This auditor sent no input, so something else changed it.
These floors are therefore for the launcher, whose PNG is 219,605 B:

| floor (launcher screen) | median ms | min-max |
|---|---:|---|
| calibration: `:` between the two `date` calls | 17 | 15-23 |
| mksh `time screencap -p >/dev/null` (real) | **650** | 630-680 |
| mksh `time screencap >/dev/null` (real) | **230** | 220-330 |
| `date` clock `screencap -p` / raw, minus the 17 ms calibration | 653 / 235 | |
| `adb exec-out cat` of the saved 219.6 KB PNG (host wall) | 64 | 61-72 |

The two clocks agree once calibrated (650 vs 653, 230 vs 235). Calibrated, the Settings-screen floors above are ~621 ms for
`screencap -p` and ~232 ms for raw capture.

- PNG size 172,614 B on Settings (172.6-173.6 KB across captures) and 219,605 B on the launcher. Raw capture is 10,368,016 B
  (RGBA plus a 16 B header) on both.
- Where the stock 687 ms goes on Settings, derived from the calibrated medians above [E: differences of medians, not profiled]:
  capture ~232 ms, PNG encode ~389 ms (621 - 232), and host, USB and process overhead ~66 ms (687 - 621). On the launcher, encode is
  ~420 ms (650 - 230): a bigger PNG takes longer to encode. adb2 removes ~20 ms of that overhead. The other ~30 ms is
  process start plus a USB round trip, and 173 KB at the measured cat rate costs a few tens of ms but overlaps the encode.
  **About 90% of the screenshot is device-side `screencap -p`, and about 57% is PNG encode.** No host-side client can go below the
  ~621-650 ms device floor on this phone. The #74 levers are a faster device-side encoder, a raw or compressed frame path, or skipping encode (agent-side).
- The A04 baseline for comparison was 827 ms stock / 827 ms adb2 (phase1-signoff AUDIT).

## Raw-protocol floors (`20261221-095252-usb-a32-floor`, stock adb server, no client process)

All six byte checks are SAME as stock. Medians, n=30 unless noted: `host:devices` 0.21 ms, `exec:true` 16.25 ms, `shell,v2:true` 16.28 ms,
`shell,v2:getprop` 28.65 ms, `abb_exec:package list packages` 20.55 ms, `exec:cmd package list packages` 58.61 ms, 50x getprop in one shell
710.70 ms (n=10), and a persistent sh with 50 sequential round trips 843.44 ms (n=10). adb2 `shell true` at 20.1 ms is 3.8 ms above the raw
`shell,v2:true` floor. That 3.8 ms is process spawn plus the version and features pre-flight [E], as on the emulator.

## PLAN section 2 targets on this phone

| class | target [E] | usb-a32 adb2 [M] | status and cause |
|---|---|---:|---|
| A `devices` | ~2.5 ms | 2.2 ms | **met** |
| B `shell true` | ~7 ms | 20.1 ms | **MISSED**: raw `shell,v2:true` floor alone is 16.28 ms on this phone (USB 2.0 round trips + device fork). It is an emulator target |
| C 50x getprop | <= 11 ms | 1811.8 ms (gated 1848.4) | **MISSED**: 50 processes x device fork. Needs one round trip to a fork-free agent (phase 2) |
| D pm list | ~3.5 ms | 75.5 ms | **MISSED**: no `abb_exec` route yet (raw floor 20.55 ms) |
| E push/pull 100 MiB | ~same | 1.00x | met (passthrough parity) |
| F 1000 x 4 KiB | <= 40 ms | 754.4 ms | **MISSED**: passthrough to stock sync |
| G screencap | ~100-150 ms | 682.9 ms | **MISSED**: device `screencap -p` is ~621 ms on Settings and 650 ms on the launcher (encode ~389-420 ms [E]), #74 |
| H uidump | ~50-150 ms | 2508.7 ms | **MISSED**: device uiautomator JVM start + dump (phase 4) |

The causes are also in `adb2-usb-a32/20261221-095903/MISSED.md`, so the showcase prints them.

## Finding: one indefinite hang of adb2 native `exec-out` (16 MiB) without `--timeout`

During the extra probe (round 5, warmup iteration, about 09:30:40), `target/release/adb2 -s usb-a32 exec-out 'head -c 16777216 /dev/zero'`
(no `--timeout`) made no progress for **about 10 minutes, at 0% CPU**. The auditor stopped it (its own process, PID 139) at 09:40:56, after
taking diagnostics (`host-logs/hang-*.txt`):
- **adb2:** blocked in `__recvfrom` (`sample`, 2627/2627 samples). Its stdout (`/dev/null`) offset was 579,580 B, so it had received 579,580 of
  16,777,216 bytes. The adb2 <-> server socket (5146) had empty send and receive queues (`netstat`).
- **device:** the `head` process (parent adbd) was in `wait_woken`, with stdout on `/dev/pts/0`. That is expected: `exec:` without the shell
  protocol runs in a raw-mode PTY (`daemon/shell_service.cpp:841-846` at android-17.0.0_r2) [C]. So `head` was blocked writing into a
  PTY that adbd was not draining.
- **cleanup:** after the kill, the device `head` was gone (PTY SIGHUP). The transport stayed healthy: `transport_id:3`, and the next
  commands worked.
- **cause:** not attributed. adb2's copy loop (`crates/adb2-core/src/transport.rs` `ExecSession::copy`, a blocking `read` into a 64 KiB
  buffer) behaves like stock `copy_to_file`. Nothing was queued anywhere on the host side, so the stall sat between the stock adb server
  and adbd (flow control), with adb2 as the client. [E] The same could happen to stock adb, but it was not observed.
- **rate:** 1 stall in 256 adb2 16 MiB runs in this session, versus 0 in 164 stock runs. adb2: 92 without `--timeout` (70 timed + 21
  warmups + the hung one), 104 with it, and 60 in the repro. Stock: 104 in the probe and 60 in the repro. A dedicated repro
  (`20261221-095316-usb-a32-stall`: 60 stock + 60 adb2, alternating, 30 s watchdog) gave **0/120 stalls**. One event cannot separate the
  two binaries.
- **impact:** without `--timeout` the CLI waits forever, which goes against the agent rule "every wait has a timeout" (PLAN section 4) for
  the default path. `--timeout` exists (#31) but is opt-in. Recommended follow-up: an issue to (a) reproduce under load with both
  binaries, and (b) consider a default no-progress timeout for native streams.

## Verdict summary (usb-a32, USB 2.0)

CONFIRMED faster: `devices` 4.75-5.81x, `shell true` 1.66-1.68x, `exec-out true` 1.43-1.71x, getprop 1.23-1.39x, pm list 1.15-1.27x,
50x sequential 1.32-1.34x, screencap 1.01-1.03x (~20 ms; PNG bytes identical).
Parity (no speedup, none claimed): 50x in one shell, uiautomator dump, push, pull, 1000x4K (passthrough).
CONFIRMED cost: `version` passthrough 0.70-0.90x (+1.5 to +5.2 ms, #28).
INVALID: dumpsys window (noise > 25%; indicative 1.07-1.18x); triple 1 (drift, rustc); triple 3 except its clean windows; and the loaded
probes (`*-extra` timings, `094336-screencap`).
Deviations: the stray 5037 listener (see Host conditions), and the per-window rule chosen after seeing data.
Open: one adb2 `exec-out` hang without `--timeout` (below the screenshot section; not attributed).
Not measured: APK install and `flutter test -d` (installing was not allowed).
Not measured: APK install, `flutter test -d` (installing was not allowed).
