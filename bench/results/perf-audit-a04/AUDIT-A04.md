# Perf audit, usb-a04: new USB phone baseline (origin/main c4fece9) and PR #24 final code (8a0cf26)

perf-auditor, 2026-12-20/21, session 01Fmt95Bv4SPvXtVJ9DCuSef. All numbers are [M], measured in this session; ratios are
stock median / adb2 median. Device `usb-a04`: a lower-end Android 14 arm64 phone (8 cores) on **USB 2.0 (480 Mb/s)**, held by a
private adb server on port 5146 (`transport_id:4` throughout). Its serial, model and property values are not committed
(`serial: usb-a04` in every file). **This is a new baseline: do not mix it with the S24 Ultra (`*-usb`) results.**
Host: Apple M2 Pro, stock adb 1.0.41 / 37.0.0. Release builds from clean worktrees. adb2 (main) bin-sha256 07de61cb...;
adb2 (spike) at 8a0cf26 and agent `adb2-agent-c6f33c4c54ae` (391888 bytes, aarch64).

## Host conditions (read this first)

The host was shared and busy: other sessions ran two emulators, a VM and cargo builds, and load1 jumped from about 3 to 6-14
several times. Every timed block started only when load1 < 4, no rustc or hyperfine was running, nothing listened on 5037
and the phone was `device` on 5146 (`probes/gate.sh`). Load was sampled every 5 s (`host-logs/*load*.txt`), and from 23:32
so were the 5037 listener and the phone state (`host-logs/state.txt`). The task's load1 < 4 is applied as a start gate.
**In-run rule**, set by this auditor after the first runs showed mid-run spikes (so the threshold was chosen after seeing data):
a run is load-flagged if any 5 s sample during it reaches load1 >= 6. rustc sightings are recorded but do not disqualify.
Any 5037 listener or a phone state change disqualifies. Unused load-flagged runs carry `INVALID.md` (so `showcase.py` skips
them). The rest carry `NOTES.md` with their in-run max.

A stray adb server from another session (no `ADB_USB=0`, `-L tcp:5037`) listened on 5037 from 23:17:28 until the
coordinator stopped it at about 23:31. It held no device (the phone stayed on 5146). It overlapped only stock run
`20261220-231700`, which is INVALID anyway (load1 13.7). No other timed run overlapped it (state samples: `5037=` empty).

## 1. Standard set, `bench/run.sh` (origin/main), USB 2.0

Runs (session `a04-20261220-231949` unless noted):

| dir | role | in-run load1 (start / max) | status |
|---|---|---|---|
| `stock-adb-usb-a04/20261220-231209` (session a04-20261220-231209) | stock | 2.95 / 5.09 | valid, drift reference |
| `adb2-usb-a04/20261220-231437` (session a04-20261220-231209) | adb2 | 3.96 / 3.96 | valid, superseded |
| `stock-adb-usb-a04/20261220-231700` | stock | 3.21 / 13.69 + stray 5037 server | **INVALID** |
| `stock-adb-usb-a04/20261220-233232` | stock | 3.97 / 6.17 | load-flagged, INVALID.md, unused |
| `adb2-usb-a04/20261220-233457` | adb2 | 3.79 / 3.79 | valid, repeatability reference |
| `stock-adb-usb-a04/20261220-233715` | stock | 2.23 / 10.38 | load-flagged, used as "stock before" (see below) |
| **`adb2-usb-a04/20261220-234442`** | adb2 | 3.86 / 3.87 | **headline** |
| **`stock-adb-usb-a04/20261220-234703`** | stock | 1.48 / 2.86 (rustc in 2 samples) | **headline** |
| `adb2-usb-a04/20261220-234929` | adb2 | 2.88 / 6.32 | load-flagged, INVALID.md, unused |
| `stock-adb-usb-a04/20261220-235754` | stock | 3.96 / 6.27 | load-flagged, INVALID.md, unused |

No consecutive stock-adb2-stock window was fully clean. The headline pair, adb2 `234442` and the stock run right after it
(`234703`), are both clean. The stock run right before it (`233715`) is load-flagged, but `compare.py 233715 234703
--max-drift 15` passes (max +12.6%, d_pull_100m), and its medians are equal or *faster* than the clean run's, so the load did
not flatter adb2. Also `compare.py 231209 234703 --max-drift 15` passes (clean vs clean, 35 min apart; max +13.9%, d_pm_list).
Stock creeps up over time on this phone (shell true 37.9 -> 41.7 ms over 35 min), so ratios are given against both stock
runs. All 14 workloads were verified (14/14 PASS); no sd/mean above 25% in the three runs (max 15%, adb2 d_uidump).

| workload | via | stock 233715 | stock 234703 | adb2 234442 | ratio (range) |
|---|---|---:|---:|---:|---:|
| `devices` (host) | native | 12.7 | 12.8 | 2.0 | **6.3x** |
| `exec-out true` | native | 42.3 | 43.3 | 29.3 | 1.44-1.47x |
| `shell true` | native | 38.9 | 41.7 | 29.5 | 1.32-1.41x |
| `shell getprop X` | native | 57.9 | 59.3 | 46.5 | 1.24-1.27x |
| 50x `shell getprop`, sequential | native | 2789.5 | 2951.7 | 2332.2 | 1.20-1.27x |
| `shell pm list packages` | native | 97.8 | 106.9 | 88.4 | 1.11-1.21x |
| `shell dumpsys window windows` | native | 103.1 | 110.1 | 96.0 | 1.07-1.15x |
| 50x getprop in one shell | native | 1030.8 | 1033.0 | 1007.0 | 1.02-1.03x |
| `exec-out screencap -p` | native | 886.2 | 897.4 | 878.2 | 1.01-1.02x |
| `exec-out uiautomator dump` | native | 2992.3 | 3019.4 | 3003.1 | 1.00-1.01x |
| `version` (host) | passthrough | 12.5 | 12.2 | 13.9 | 0.88-0.90x (passthrough cost) |
| push 100 MiB | passthrough | 3089.2 | 3065.3 | 3062.6 | 1.00-1.01x |
| pull 100 MiB | passthrough | 3747.9 | 4219.9 | 3791.6 | 0.99-1.11x |
| push 1000 x 4 KiB | passthrough | 2534.4 | 2534.4 | 2542.2 | 1.00x |

Corroboration: the first clean pair (stock `231209`, adb2 `231437`, other session id, both under the rule) gives the same
picture: devices 5.74x, shell true 1.41x, exec-out true 1.39x, getprop 1.25x, 50x sequential 1.21x, pm list 1.19x,
screencap 0.96x, uidump 1.00x, version (passthrough) 0.85x.

What it says: the saving is the ~10-13 ms of client overhead per call. On this phone a device round trip with a process start
costs 25-30 ms, so single calls gain only 1.2-1.5x. `devices` is host-only and gains 6x. Bulk and heavy device work is 1x.
Passthrough rows are 1x by construction and are not speedups. adb2 repeatability (`233457` vs `234442`): every device row
within 8.7%; `h_devices` -17% and `h_version` -14% (2.4 vs 2.0 ms and 16.1 vs 13.9 ms, sub-ms scale).

Byte check, beyond run.sh's string compare: `20261221-000134/cmp-main-adb2-vs-stock.txt`. Fourteen commands (devices,
devices -l, getprop, exit codes 3 and 5, stderr split, binary exec-out of 328 KB and 528 KB, pm list, CRLF, no trailing
newline) gave `cmp`-identical stdout and stderr and equal exit codes, all `via native`.

## 2. PR #24 final code (resident agent + `serve --stdio`, parallel check at agent open), USB 2.0

Sources:
- `spike-m1m2/usb-a04-20261221-000545/`: `spike_m1m2.sh`, VALID; stock drift A 4.3 / B 0.1 / C 4.0 %; 1000 distinct names of 1531.
  Phone classified physical (`ro.kernel.qemu=0`), so value files stayed in scratch (`VALUES-REDACTED.txt`).
- `perf-audit-a04/20261221-000134/probe/`: `probes/a04.py`, true medians (`statistics.median`), each block load-gated.
- `perf-audit-a04/20261221-000134/probe-coldpush-rerun/`: the first-deploy block repeated with its own stock bracket,
  because the first coldpush block reached load1 6.76.

Stock comparators, same session (probe before / after; rerun before / after): `adb shell getprop ro.build.version.sdk`
61.8 / 65.1; 62.8 / 63.2 ms. `adb shell getprop` (dump of all 1531) 101.4 / 103.2; 101.5 / 99.7 ms. Every drift is 5.3% or less.

### Cold start: new process, spawn -> first answer (medians, n=20)

| path | adb2 | stock (same information) | ratio |
|---|---:|---:|---:|
| 1 lookup, agent present | 115.7 | 61.8-65.1 (`adb shell getprop X`) | **0.53-0.56x (slower)** |
| 1 lookup, agent absent (deploy every rep) | 491.3 (rerun; 502.2 first block) | 62.8-63.2 | **0.13x** |
| 1000 names, agent present | 127.5 (spike_e2e n=10: 133.8) | 101.4-103.2 (dump of all) | **0.79-0.81x (slower)** |
| 1000 names, agent absent | 505.3 (rerun; 510.2 first block) | 99.7-101.5 | **0.20x** |
| 2nd request in the same process: 1 lookup / 1000 names | 1.9 / 9.2 | - | - |

**Verdict: cold start does NOT beat stock on this phone.** A one-shot adb2 read is about 2x slower than one stock call. adb2
pays off from the 2nd call in the same `serve` (one lookup: 115.7 + 1.9 < 2 x 62).

### Parallel-check cost (task 3): raw `exec:` round trips, no client process (`probe/`, n=30)

| what | median ms |
|---|---:|
| the exact agent.rs:120 check (`sha256sum`; `stat`; `id -un`) | **96.7** |
| `exec:true` | 25.1 |
| `exec:id -un` alone | 47.8 |
| `exec:sha256sum <agent>` alone | 48.5 |
| `exec:stat -c '%a %U' <agent>` alone | 48.4 |
| agent start to first byte (HELLO) | 51.2 |
| same check through stock `adb shell '<check>'` | 118.4 |

The check takes three process starts on the device (about 24 ms each beyond `exec:true`). Hashing is not the cost: sha256sum
of the 392 KB agent costs the same as `id`. Because open waits for max(agent start, check), the check (96.7) is the
critical path. It is about 45 ms longer than the agent start (51.2) and explains most of the 115.7 ms cold one-lookup.
[E, not profiled] Dropping it to the agent-start bound would give about 70 ms, which is still slower than a 62 ms stock call.
The PR #24 body's estimate (about 150 ms for the check) was made for the S24 Ultra. On this phone the check measures 96.7 ms
as a raw round trip, or 118.4 ms through a stock `adb shell`.

### Verdicts against PR #24's statements, on this phone

| statement / target | measured here | verdict |
|---|---|---|
| phone cold start for the final code "expect slower than stock" [E in PR body] | 115.7 / 127.5 ms vs 62-65 / 100-103 ms stock | CONFIRMED: slower (0.53-0.81x) |
| M1 1000 getprop, one request, warm <= 100 ms | 13.0 ms (1000 names); 33.6 ms (all 1531) | PASS |
| M1 1000 separate requests <= 100 ms | 1697.6 ms | MISSED |
| M2 warm `devices` <= 0.1 ms | 0.0056 / 0.014 ms | PASS (work avoided) |
| M2 warm `shell true` <= 2 ms | 25.7-26.0 ms | MISSED (device process start) |
| M2 `agent.getprop` <= 2 ms | 1.48-1.55 ms median (p99 11.7) | PASS on median |
| "warm all-props 4.5-6x" (S24 audit) | 2.4x vs warm dump, 3.0-3.1x vs stock CLI | lower on this phone |

### Warm: one `serve`, agent open, after warm-up

| case | adb2 median | comparator | ratio |
|---|---:|---:|---:|
| all 1531 names, one request (interleaved with the next row, n=100) | **33.6** | warm `shell getprop` dump through the same serve: 82.2 | **2.4x** (same information, both warm) |
| same | 33.6 | stock CLI `adb shell getprop`: 101.4 / 103.2 | **3.0-3.1x** |
| 1000 of 1531 names, one request (spike, n=30) | 13.0 | stock C 104.6 / 100.4 | 8x (NOT the same information: 1000 of 1531) |
| `agent.getprop` single (probe n=200 / spike n=1000) | 1.55 / 1.48 | stock `adb shell getprop X` 61.8-65.1 | ~40x |
| 1000 separate `agent.getprop`, total (n=5) | 1697.6 | - | misses the 100 ms M1 target |
| `devices` (track-devices cache; probe n=200 / spike n=1000) | 0.014 / 0.0056 | stock CLI 12.7-12.8 | host work avoided, not transport |
| `shell true` via serve (shell v2; n=100 / n=300) | 25.7 / 26.0 | stock CLI `shell true` 38.9-41.7 (run.sh) | ~1.5x, misses the 2 ms M2 target |
| `agent.exec true` (n=100 / n=1000) | 29.2 / 28.4 | - | slower than shell v2 `true` on this phone |

Noise: `devices` and `ping` have sd/mean of 63% and 36% (microsecond scale). In the probe, `cold_one_lookup_second_request`
(52%) and `cold_1000_names_second_request` (26%) are noisy (n=20, few-ms scale). Everything else is under 25%.

### Correctness

- spike_m1m2: the 1000 values adb2 returns through serve equal the line-wise stock loop before, right after and at the end:
  0 unexplained differences, 0 volatile lines. That is 1003 lines for 1000 values: one value spans several lines.
- The one-lookup cold answers (agent present and absent) equal `adb shell getprop ro.build.version.sdk`, via `agent`.
- The probe's own value check (`20 value mismatches over 20x1000`, `1 of 1531`) is a **probe artefact**. Its dump parser keeps
  only the first line of the one multi-line property (`persist.sys.boot.reason.history`), as checked offline. A multi-line
  parser comparing the warm all-names answer (1531 values) with the stock dumps from before and after matches 1530/1531, with
  `persist.sys.boot.reason.history` equal. The one difference is `cache_key.system_server.account_user_data`, a cache nonce.
  Two facts say the device really held adb2's value at that moment. First, the shell-v2 `getprop` dump read in the same serve
  right after agreed with it (the in-serve mismatch count of 1 is the multi-line property). Second, five later rounds each
  read stock, `agent.getprop`, batched getprop and serve `shell getprop`, and all of them agreed, `via agent`. Stock before,
  stock after and now hold the same nonce, which is odd for a counter, but the same-moment shell read rules out an adb2 error.
- Every adb2 answer in the cold and warm tables was asserted `via: agent`.

### Disclosures

- spike_m1m2 run `000545`: load1 reached 6.93 at 00:06:16-00:06:31 (during stock B_before, a 19.5 s device-side loop that
  agrees with B_after within 0.1%) and 6.12 at 00:07:32 (during `m2_agent_exec_true`). Every other adb2 case in it ran at load1
  5.56 or less. The probe's clean `warm_agent_exec_true` (29.2 ms) agrees with it (28.4).
- Phone cleanup: `/data/local/tmp/adb2-agent-*` removed; `/data/local/tmp` matches its pre-run listing. run.sh removed its
  `adb2-bench` dir. No setprop was used (the PR #24 audit's `fresh` mode leaves a property behind, so it was not run).
- The committed probe scripts have the serial replaced by `usb-a04`. Pass the real serial to re-run them.
- README showcase was not regenerated. `bench/showcase.py` keys transports by `emulator` / `usb` only. A dry run put this
  phone into the single `usb` column, displacing the S24 Ultra rows and marking `adb2-usb/20261220-210416` "superseded", so it
  cannot show a second USB device cleanly.

## Suspicious or notable (for the coordinator)

- The stray 5037 server (other session, no `ADB_USB=0`) from 23:17:28 to about 23:31. While diagnosing it, this auditor ran one
  `adb -P 5037 devices` at about 23:25 against that running server. It only listed emulators 5580/5584 and did not start a
  server, but it was a command outside the private port.
- Another session's hyperfine ran at 00:15:32, between probe blocks (the gate waited it out). None ran during a timed block.
- `stock-adb-usb-a04/20261220-233715` breaks the in-run rule (max 10.38) but is used as stock-before. It is not slower than the
  clean `234703`, so it cannot inflate adb2's ratio. The ratio range is reported against both.
- spike_m1m2 run `000545` reached load1 6.93 (see Disclosures). It is not re-run; its cases agree with the gated probe blocks.
- **CI:** `bench/showcase.py --check` (`.github/workflows/ci.yml`) reports this branch's README as stale. Regenerating would
  put the A04 into the single `usb` column and displace the S24 Ultra rows, so it is not regenerated. It needs a per-device
  transport key in `showcase.py`, or a decision.
