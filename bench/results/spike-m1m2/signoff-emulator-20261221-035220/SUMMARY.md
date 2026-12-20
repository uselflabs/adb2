# Summary of signoff-emulator-20261221-035220

date: 2026-12-20T20:52:20Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP  
serial: emulator-5574  server_port: 5157  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 2.93 3.12 3.54 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 4184.33 14407.60  
git branch: perf/phase1-signoff  
git HEAD: 7473aae280a83756ab4240f0366395eed29389a4  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 19.08 | 19.17 | 0.5 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2197.81 | 2200.46 | 0.1 | PASS |
| C: one `adb shell getprop` (dump all), per run | 20.30 | 20.50 | 1.0 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| cold_new_process_1000_names_spawn_to_response | 10 | 21.2704 | 22.6709 | 23.0370 | 23.0370 | 23.6278 |
| cold_new_process_one_getprop_spawn_to_response | 10 | 18.8046 | 19.6788 | 20.4557 | 20.4557 | 20.9773 |
| m1_getprop_1000_names_one_request | 30 | 2.7934 | 3.4432 | 3.9483 | 4.1008 | 4.3633 |
| m1_getprop_1000_separate_requests_total | 5 | 927.1157 | 936.1963 | 946.1677 | 946.1677 | 955.5858 |
| m1_getprop_separate_per_request | 5000 | 0.5002 | 0.9375 | 1.0799 | 1.2275 | 2.0576 |
| m2_agent_exec_true | 1000 | 2.9730 | 3.5167 | 3.9302 | 4.2882 | 4.6353 |
| m2_agent_getprop_single | 1000 | 0.5955 | 0.9407 | 1.0812 | 1.2072 | 1.4024 |
| m2_devices | 1000 | 0.0046 | 0.0053 | 0.0086 | 0.0107 | 0.0132 |
| m2_ping | 1000 | 0.0043 | 0.0046 | 0.0050 | 0.0087 | 0.0102 |
| m2_shell_true_shell_v2 | 300 | 3.0909 | 3.4869 | 3.7877 | 4.2474 | 4.8552 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 20.4 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.44 ms vs fairest stock 20.4 ms = **6x**; vs B 639x; vs C 6x; vs 1000 x A (19126 ms) 5555x
- 1000 separate requests: 936 ms total vs 1000 x A = 19126 ms = 20.4x; vs fairest comparator 20 ms = 0.02x
- warm `true`: agent exec p50 3.52 ms, shell v2 p50 3.49 ms
