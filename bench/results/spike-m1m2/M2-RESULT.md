# M2 kill test: warm `devices` <= 0.1 ms and warm `shell true` <= 2 ms, end to end through `adb2 serve --stdio` [E]

Verdict: **`devices` PASS (4.4 us p50). `shell true` MISSED when it forks on the device (3.6 ms emulator, 33 ms phone); the fork-free
equivalent (agent.getprop, same channel) is 0.95 ms p50 on both devices, which would PASS.**

Driver: `crates/adb2-cli/examples/spike_m2.rs` spawns `adb2 serve --stdio`, writes one JSON-RPC line, reads one line; the clock covers write
to full response line. 1000 requests per case after 50 warm-up; raw per-request ns in `m2/*.ns`. Dirs as in M1-RESULT.md.

| Method [M], p50 / p90 / p99 ms | Target | Emulator `emulator-20261220-195406` | USB phone `usb-phone-20261220-195826` |
|---|---:|---:|---:|
| `ping` (stdio + JSON only) | - | 0.0046 / 0.0070 / 0.0126 | 0.0051 / 0.0065 / 0.0147 |
| `devices` (track-devices cache) | <= 0.1 | **0.0044 / 0.0051 / 0.0120 PASS** | **0.0047 / 0.0067 / 0.0145 PASS** |
| `agent.getprop` (fork-free, warm agent) | - | 0.949 / 1.126 / 1.299 | 0.938 / 1.295 / 14.2 |
| `shell` `true` -> agent exec (fork+exec on device) | <= 2 | **3.59 / 4.29 / 5.21 MISSED** | **33.0 / 52.3 / 58.4 MISSED** |
| `agent.exec ["true"]` | - | 3.66 / 4.18 / 5.36 | 31.9 / 73.2 / 98.0 |
| `shell` `true;` -> fresh shell v2 connection (comparison) | - | 3.65 / 4.17 / 8.06 (n=300) | 32.9 / 37.7 / 44.9 (n=300) |

`devices` is a lookup of a pre-rendered JSON string fed by a `host:track-devices` thread; it never touches a socket, so it is 20x
under the target, and the number is dominated by two pipe hops between the driver and `adb2`.
Cold costs [M] (first call in a fresh `serve`): agent open when already deployed 30-146 ms (exec of `getprop` for the ABI, `sha256sum`
check, start); first push of the 338 KB agent adds ~0.4 s on the emulator.

Cause of the `shell true` miss: forking and exec'ing a process on the device. Derived: exec 3.59 ms - fork-free round trip 0.95 ms = 2.6 ms of
device-side spawn on the emulator; on the phone 33.0 - 0.94 = 32 ms. A fresh shell v2 connection costs the same as the agent's fork
(3.65 vs 3.59 ms), so the agent does not make forking commands faster; it only removes the fork for ops it implements itself.
No simpleperf profile was taken (derived from the paired measurements above).
Proposal: re-state the M2 shell target as "<= 2 ms for ops the agent runs in-process (getprop, stat, read_file, and later cat/ls/hash)",
and keep forking commands at their device floor (about 3 ms emulator, about 30 ms this phone). Do not promise 2 ms for arbitrary `shell`.
