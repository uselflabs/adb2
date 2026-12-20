# M2 kill test: warm `devices` <= 0.1 ms and warm `shell true` <= 2 ms [E], end to end through `adb2 serve --stdio`

Verdict: **`devices` PASS (4.8 us p50 emulator, 10.9 us phone). `shell true` MISSED: 3.4 ms emulator, 35.6 ms phone, because the device forks.
A fork-free op over the same warm channel (agent.getprop) is 0.97 ms / 1.10 ms p50, under 2 ms, but it is not `shell true`.**

Same runs and method as M1-RESULT.md (`emulator-20261220-211607/`, `usb-phone-20261220-211641/`). Each request is one JSON line written and
one read, 1000 requests after 30 warm-up (300 for the shell v2 case); raw ns in `m/*.ns`. `devices` is answered from the `host:track-devices`
cache only while the tracker is healthy; if it is down the server is queried directly, and if that fails the request is an error (never a
stale or empty list).

| Method [M], p50 / p90 / p99 ms | Target | Emulator | USB phone |
|---|---:|---:|---:|
| `ping` (stdio and JSON only) | - | 0.0047 / 0.0074 / 0.0100 | 0.0096 / 0.0166 / 0.0293 |
| `devices` | <= 0.1 | **0.0048 / 0.0051 / 0.0090 PASS** | **0.0109 / 0.0177 / 0.0564 PASS** |
| `agent.getprop` (fork-free) | - | 0.967 / 1.097 / 1.239 | 1.098 / 1.516 / 3.091 |
| `agent.exec ["true"]` (fork+exec on device) | <= 2 | **3.429 / 3.779 / 4.209 MISSED** | **35.14 / 39.34 / 42.15 MISSED** |
| `shell` `true` (shell v2, the stock path; `shell` never uses the agent) | <= 2 | 3.417 / 3.778 / 4.260 | 35.59 / 39.62 / 42.84 |

Cause: forking and exec'ing `true` on the device costs about 2.5 ms on the emulator (3.43 - 0.97) and about 34 ms on this phone (35.14 - 1.10),
derived from the paired measurements; the agent's fork is no cheaper than a fresh shell v2 connection (3.43 vs 3.42 ms; 35.1 vs 35.6 ms).
No simpleperf profile was taken. Proposal: the M2 shell target applies to ops the agent runs in-process (getprop, stat, read_file, later
cat/ls/hash), measured at about 1 ms; forking commands stay at the device floor (about 3 ms emulator, about 35 ms this phone).
