# Summary of audit-emulator-20261220-214634

date: 2026-12-20T14:46:34Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP (Pixel_10_b arm64, console 5582), server 5157  
serial: emulator-5582  server_port: 5157  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.50 5.33 5.84 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 1201.46 3881.48  
git branch: HEAD  
git HEAD: 4cfbd805ae55539be41e739f5dcadf2da1042579  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 20.28 | 19.63 | 3.2 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2556.88 | 2306.93 | 9.8 | PASS |
| C: one `adb shell getprop` (dump all), per run | 42.91 | 21.78 | 49.2 | FAIL |

Run validity (all drift gates): **INVALID: do not quote**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 3.0523 | 3.6121 | 4.3367 | 5.0785 | 16.9490 |
| m1_getprop_1000_separate_requests_total | 5 | 962.8927 | 977.1463 | 999.5186 | 999.5186 | 1048.3779 |
| m1_getprop_separate_per_request | 5000 | 0.5653 | 0.9815 | 1.1620 | 1.3352 | 2.6848 |
| m2_agent_exec_true | 1000 | 3.0758 | 3.6963 | 4.1000 | 4.6077 | 7.7519 |
| m2_agent_getprop_single | 1000 | 0.6652 | 1.0519 | 1.2202 | 1.3911 | 1.6847 |
| m2_devices | 1000 | 0.0049 | 0.0050 | 0.0057 | 0.0138 | 0.0175 |
| m2_ping | 1000 | 0.0046 | 0.0047 | 0.0047 | 0.0073 | 0.0148 |
| m2_shell_true_shell_v2 | 300 | 3.1970 | 3.7028 | 4.1221 | 4.8035 | 5.2197 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 32.3 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.65 ms vs fairest stock 32.3 ms = **9x**; vs B 666x; vs C 9x; vs 1000 x A (19955 ms) 5466x
- 1000 separate requests: 977 ms total vs 1000 x A = 19955 ms = 20.4x; vs fairest comparator 32 ms = 0.03x
- warm `true`: agent exec p50 3.70 ms, shell v2 p50 3.70 ms
