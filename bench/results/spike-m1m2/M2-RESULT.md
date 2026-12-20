# M2 kill test: warm `devices` <= 0.1 ms and warm `shell true` <= 2 ms [E], end to end through `adb2 serve --stdio`

Verdict: **`devices` PASS (5.0 us p50 emulator, 10.5 us phone). `shell true` MISSED: 3.49 ms emulator, 35.3 ms phone, because the device forks.
A fork-free op over the same warm channel (agent.getprop) is 0.96 ms / 1.18 ms p50, under 2 ms, but it is not `shell true`.**

Same runs and method as M1-RESULT.md (`emulator-20261220-233443/`, `usb-phone-20261220-221612/`; true medians). These are warm numbers: one running `serve` process,
agent started and warmed up, each request one JSON line written and one read, 1000 requests after 30 warm-up (300 for the shell v2 case); raw ns in
`m/*.ns`. They exclude process start, deploy and the agent start (cold numbers are in M1-RESULT.md). `devices` is answered from the
`host:track-devices` cache only while the tracker is healthy; if it is down the server is queried directly (after a version check), and if that fails
the request is an error (never a stale or empty list); a stale server is the typed error -32002. The cache avoids work, it is not a faster transport.

| Method [M], p50 / p90 / p99 ms | Target | Emulator | USB phone |
|---|---:|---:|---:|
| `ping` (stdio and JSON only) | - | 0.0046 / 0.0057 / 0.0092 | 0.0119 / 0.0197 / 0.0320 |
| `devices` | <= 0.1 | **0.0050 / 0.0073 / 0.0099 PASS** | **0.0105 / 0.0192 / 0.0303 PASS** |
| `agent.getprop` (fork-free) | - | 0.955 / 1.133 / 1.326 | 1.182 / 1.451 / 2.620 |
| `agent.exec ["true"]` (fork+exec on device) | <= 2 | **3.621 / 4.057 / 4.472 MISSED** | **35.52 / 39.53 / 42.36 MISSED** |
| `shell` `true` (shell v2, the stock path; `shell` never uses the agent) | <= 2 | 3.485 / 3.891 / 4.462 | 35.34 / 39.82 / 43.85 |

Cause: forking and exec'ing `true` on the device costs about 2.6 ms on the emulator (3.62 - 0.96) and about 34 ms on this phone (35.5 - 1.18),
derived from the paired measurements; the agent's fork is no cheaper than a fresh shell v2 connection (3.62 vs 3.49 ms; 35.5 vs 35.3 ms).
No simpleperf profile was taken. Proposal: the M2 shell target applies to ops the agent runs in-process (getprop, stat, read_file, later
cat/ls/hash), measured at about 1 ms; forking commands stay at the device floor (about 3 ms emulator, about 35 ms this phone).
