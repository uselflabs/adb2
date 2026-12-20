# Summary of emulator-20261220-225455

date: 2026-12-20T15:54:55Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.91 6.37 5.98 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 588.03 1871.89  
git branch: spike/t13-resident-agent  
git HEAD: f452fd5d2b659eee56bb6565f2c6471d9a0aaae0  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 21.08 | 18.93 | 10.2 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2267.21 | 2203.62 | 2.8 | PASS |
| C: one `adb shell getprop` (dump all), per run | 20.91 | 20.73 | 0.9 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| cold_new_process_1000_names_spawn_to_response | 10 | 18.6270 | 19.6349 | 20.8074 | 20.8074 | 20.9462 |
| cold_new_process_one_getprop_spawn_to_response | 10 | 15.6504 | 16.5245 | 17.9003 | 17.9003 | 20.2679 |
| m1_getprop_1000_names_one_request | 30 | 2.8845 | 3.3810 | 3.7601 | 3.9911 | 3.9946 |
| m1_getprop_1000_separate_requests_total | 5 | 980.0782 | 991.5529 | 1001.7357 | 1001.7357 | 1031.9454 |
| m1_getprop_separate_per_request | 5000 | 0.4795 | 0.9865 | 1.1636 | 1.4969 | 2.7946 |
| m2_agent_exec_true | 1000 | 3.0088 | 3.6215 | 4.2188 | 5.7820 | 19.8024 |
| m2_agent_getprop_single | 1000 | 0.6617 | 1.0072 | 1.1649 | 1.3521 | 1.6912 |
| m2_devices | 1000 | 0.0045 | 0.0050 | 0.0083 | 0.0165 | 0.0180 |
| m2_ping | 1000 | 0.0044 | 0.0047 | 0.0077 | 0.0140 | 0.0372 |
| m2_shell_true_shell_v2 | 300 | 2.9907 | 3.4682 | 3.8903 | 4.6204 | 5.9261 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 20.8 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.38 ms vs fairest stock 20.8 ms = **6x**; vs B 661x; vs C 6x; vs 1000 x A (20007 ms) 5918x
- 1000 separate requests: 992 ms total vs 1000 x A = 20007 ms = 20.2x; vs fairest comparator 21 ms = 0.02x
- warm `true`: agent exec p50 3.62 ms, shell v2 p50 3.47 ms
