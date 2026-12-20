# M1 kill test: 1000 getprop ops in one session <= 100 ms [E]

Verdict: **PASS pipelined / batched (2.6 ms emulator, 4.0 ms USB), MISSED sequential round trips (~0.98 s emulator, ~1.27 s USB)**.
M1 is only reachable by sending the ops without waiting for each answer; per-op latency is the transport round trip, not the agent.

Runs (each dir has env.txt, raw `.ns` latencies, `RESULT.raw.txt`):
- emulator TCP, arm64: `emulator-20261220-195406/` (valid: stock 50x before 1043.7 ms, after 1013.9 ms, drift 3%).
  `emulator-20261220-195050/` was taken at host load ~10 from other sessions; stock drifted 1249/1710/1383 ms. Not used for claims.
- USB 2.0, Samsung SM-S928B (server 5146): `usb-phone-20261220-195826/` (stock 50x 3109.3 -> 3350.0 ms, drift 7.7%, valid);
  `usb-phone-20261220-195132/` earlier run (stock 2886.3 -> 3349.9, drift 16%, not valid by the 15% rule; shown for spread).

| Case [M], median of 7 repeats | Target | Emulator | USB 2.0 phone |
|---|---:|---:|---:|
| 1000 getprop, one pipelined batch (1 write, 1000 reads) | <= 100 ms | **2.58 ms PASS** | **4.04 ms PASS** |
| 1 `getprop_many` request of 1000 names | <= 100 ms | 2.07 ms | 4.55 ms |
| 1000 sequential round trips (write, wait, read) | <= 100 ms | **981.8 ms MISSED** (min 950.6) | **1273 ms MISSED** (min 1128) |
| echo round trip, per op p50 (transport floor) | - | 0.90 ms | 0.91 ms |
| `exec getprop` (fork on device), per op p50 | - | 3.24 ms | 28.8 ms |
| Stock `adb shell getprop`, 50 sequential, total (same session) | - | 1043.7 / 1013.9 ms (median 20.3 ms/call) | 3109.3 / 3350.0 ms (median 62.5 / 67.1 ms/call) |
| Stock 1000 sequential, total | - | 21345 ms (median 20.16 ms/call), `emulator-20261220-195050/stock_getprop1000.ms` | not measured (50 calls take 3 s, 1000 would take ~60 s) |

Ratios against stock per call, same session [M]: emulator pipelined 1000 ops in 2.58 ms vs stock 21345 ms for 1000 calls (about 8000x);
sequential agent round trips 0.98 ms per op vs stock 20.3 ms (about 20x). USB: 1.27 ms per op vs 62.5 ms (about 49x);
50 ops pipelined are covered by the 1000 case. No row is promoted in PLAN: perf-auditor has to try to falsify first.

Cause of the sequential miss: each op is one round trip through adb server, transport and adbd, which costs ~0.9-1.1 ms on both
transports (echo p50 0.90 / 0.91 ms), the same on emulator and USB, so it is not the link. The agent adds nothing measurable:
1000 ops cost 2.6 ms when pipelined, i.e. 2.6 microseconds per op including the property read. Host CPU during the 8.56 s sequential
run was 0.10 s (`/usr/bin/time -l`: 0.01 user, 0.09 sys), so the host is blocked, not busy. The ~0.9 ms sits in the stock server and
adbd hops (PLAN section 1 [M]: raw `host:devices` round trip alone is 0.38 ms). Not profiled with samply or simpleperf: the host is idle
and the agent time is below what the pipelined case resolves, so a profile would show waiting only. The stock server is outside adb2's
control until M9 (own transport).
Proposal: keep M1 with the target stated as "batched / pipelined", which is the use case (class C, 50 ops = one round trip); drop the
claim for sequential single ops (floor ~1 ms, still 20-50x stock). Phase 2 `adb2 batch` must expose the pipelined form.

Correctness: 20 `ro.*` properties from the agent equal `adb shell getprop <name>` (`cmp` of name/value tables, in `verify_*.tsv`) on both
devices; `adb2 agent getprop` output equals stock output byte for byte (`emulator-20261220-195406/diff_*.out`, 116 bytes).
Fallback to shell v2 with `via: shell-v2` verified (`fallback.out`).
Note: benchmark runs used the agent build in `env.txt`; the final commit only wraps `main` in `cfg(unix)` (Windows host build) and was
re-verified for output equality, not re-timed.
