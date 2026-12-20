# perf audit of PR #24 (M1 + M2 spike: resident adb2-agent + `adb2 serve --stdio`)

Auditor: perf-auditor, 2026-12-20, session 01Fmt95Bv4SPvXtVJ9DCuSef. Audited the numbers in `M1-RESULT.md` / `M2-RESULT.md` on
`spike/t13-resident-agent` at 4cfbd80 (3.41 / 7.76 ms etc.; the PR body's older 2.58 / 4.04 ms are superseded and were not audited).
Release builds from a clean worktree at 4cfbd80; agent sha256 94f7fc19... (identical to the audited run's agent).
Host: Apple M2 Pro, stock adb 1.0.41. Not quiet: other sessions ran a second emulator and scripts; every timed run started at
load1 < 4 (recorded in each dir), 5/15-min load 4.7-6.0. No rustc running.

Result dirs (all [M]):
- `bench/results/spike-m1m2/audit-usb-phone-20261220-213955/` (USB 2.0, SM-S928B, server 5146): VALID, drift A 4.6 / B 0.2 / C 6.1 %.
- `bench/results/spike-m1m2/audit-emulator-20261220-214713/` (emulator TCP, Pixel_10_b, console 5582, server 5157): VALID, drift 2.0 / 1.4 / 7.8 %.
- `bench/results/spike-m1m2/audit-emulator-20261220-214634/`: INVALID (stock C drift 49%), kept.
- `bench/results/perf-audit-pr24/20261220-2130/`: extra probes (`probes/audit.py`, `probes/stale.py`): `usb-probe/` (cold, stock
  before/after), `emu-probe/` (cold, warm, correctness, freshness, devices staleness), `usb-probe-loaded/` (timings taken at load1 14:
  NOT used for timing; its correctness/freshness results are valid).
Ratios are stock median / adb2 median from these files (`bench/compare.py` reads hyperfine JSON and does not fit `.ns`/`.ms` files).

## Warm (one `serve` process, agent open, after warm-up), medians ms

| Workload | Emulator stock | Emulator adb2 | ratio | USB stock | USB adb2 | ratio | Verdict |
|---|---:|---:|---:|---:|---:|---:|---|
| M1 1000 props, one request vs C (`adb shell getprop` dump, cold client) | 21.3 / 23.0 | 3.43 (n=30, sd 11%) | 6x | 91.2 / 85.7 | 6.41 (n=30, sd 49%); 6.29 (n=100, sd 22%) | 14x | CONFIRMED (claim 6x / 12x) |
| same, vs warm dump-all (`shell getprop` through the same serve, shell v2) | 6.71 | 3.59 (n=100) | **1.9x** | 58.0 | 6.29 (n=100) | **9.2x** | the warm-vs-warm ratio |
| vs B (one shell, 1000 getprop) | 2293 / 2325 | 3.43 | 668x | 26394 / 26336 | 6.41 | 4100x | CONFIRMED (same work) |
| 1000 separate `agent.getprop` requests, total | - | 993 | - | - | 1077 | - | CONFIRMED (claim 946 / 1211) |
| M2 `devices` (cache hit, host-only work) | - | 0.0050 | - | - | 0.0050 | - | CONFIRMED, PASS <= 0.1; work avoided, not transport |
| `agent.getprop` single | - | 1.035 | - | - | 0.957 (sd 36%) | - | CONFIRMED (claim 0.97 / 1.10) |
| `agent.exec true` | - | 4.43 (sd 72%) | - | - | 34.7 | - | CONFIRMED MISS of <= 2 ms |
| `shell true` via serve | - | 4.20 | - | - | 36.2 | - | CONFIRMED MISS |

`exec-out getprop` is not a faster stock path: 20.7 vs `shell getprop` 20.5 ms (emulator), 80.8-82.1 vs 79.9-84.7 ms (USB).
Parsing the dump in Python costs 0.36 ms (emulator, 545 props) / 1.1 ms (USB, 1674 props): it does not change any ratio.

## Cold (what a user pays per new process), medians ms, `emu-probe/` and `usb-probe/`

| Path | Emulator | USB phone |
|---|---:|---:|
| stock `adb shell getprop` (all props) | 20.5 | 84.7 / 79.9 (before / after) |
| stock `adb exec-out getprop` | 20.7 | 80.8 / 82.1 |
| adb2: spawn serve + ping (track-devices first list) | 3.5 | 4.1 |
| adb2: spawn -> first 1000-prop answer, agent already on device | **30.5** (n=20) | **225.4** (n=20) |
| adb2: same, agent absent (push + verify + start) | **76.9** (n=10) | **493.2** (n=5) |
| adb2: second request in that process | 3.6 | 4.8 |

A one-shot adb2 read is slower than stock: 0.67x emulator, 0.36x USB (0.27x / 0.17x on first deploy). It pays off from about the 2nd
(emulator) / 3rd (USB) read in the same `serve` process. Phone cold cost is mostly the deploy check (`sha256sum`+`stat`+`id`, one shell
round trip, 120-140 ms by stock `adb shell` timing) plus the agent's fork/exec [E: not profiled].

## Correctness and freshness

- All names, not only the first 1000: adb2 (one `getprop` request, via agent) is `cmp`-identical to a stock one-shell loop over every
  name: emulator 545/545 (equal to stock before and after); phone 1673/1673 equal to stock-after (stock before differed on 1 line, a
  volatile telephony property; `usb-probe-loaded/VALUES-REDACTED.txt`, hashes match). `adb2 agent getprop X` is `cmp`-equal to `adb shell getprop X`.
- No caching: in one live serve, `debug.pa24.audit` set by stock `setprop` to one/two/three-<ns>/'' is read back right after each set
  by both `agent.getprop` and batched `getprop` (`*/fresh.txt`).
- Distinct names: phone 1000 distinct of 1673/1674; emulator 545 distinct cycled to 1000 (as the claim states).
- `devices` is not stale: after `emu kill`, serve showed `offline` 0.2 ms and `[]` 0.7 ms after a stock `track-devices` reader did;
  after `kill-server` it returns an error within 27 ms, never the old list (`emu-probe/devices_staleness.txt`).

## Noise

Per skill, sd/mean > 25% is noise. Over 25%: USB M1 headline n=30 (49%, heavy tail: max 21.8 ms); the n=100 rerun (22%) gives the same
median. Also `agent.getprop` USB (36%), emulator `agent.exec true` (72%), `devices`/`ping` (29-58%, microsecond scale). Medians agree
with the claimed run within 25% in every case except emulator `agent.exec true` (4.43 vs 3.43; 3.70 in the invalid run).
n=30 means the reported "p99" is the 2nd-largest sample; B has n=3, totals n=5.
