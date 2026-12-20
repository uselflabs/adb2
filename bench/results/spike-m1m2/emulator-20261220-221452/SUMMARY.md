# Summary of emulator-20261220-221452

date: 2026-12-20T15:14:52Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.31 3.13 3.34 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 2034.92 7256.55  
git branch: spike/t13-resident-agent  
git HEAD: fc7c7dab974c359c679d93c0d02771738618b581  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 17.79 | 18.00 | 1.2 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2105.86 | 2100.68 | 0.2 | PASS |
| C: one `adb shell getprop` (dump all), per run | 20.22 | 20.12 | 0.5 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| cold_new_process_1000_names_spawn_to_response | 10 | 10.6164 | 11.2358 | 12.3457 | 12.3457 | 12.6085 |
| cold_new_process_one_getprop_spawn_to_response | 10 | 8.0986 | 8.7485 | 9.0344 | 9.0344 | 9.1513 |
| m1_getprop_1000_names_one_request | 30 | 2.8056 | 3.4616 | 3.7498 | 4.0926 | 4.1353 |
| m1_getprop_1000_separate_requests_total | 5 | 943.3200 | 944.4365 | 953.1285 | 953.1285 | 954.3972 |
| m1_getprop_separate_per_request | 5000 | 0.5198 | 0.9463 | 1.0816 | 1.2254 | 2.7735 |
| m2_agent_exec_true | 1000 | 2.9720 | 3.4030 | 3.7378 | 4.1024 | 4.6316 |
| m2_agent_getprop_single | 1000 | 0.6275 | 0.9792 | 1.1280 | 1.3608 | 3.1548 |
| m2_devices | 1000 | 0.0046 | 0.0053 | 0.0073 | 0.0127 | 0.0276 |
| m2_ping | 1000 | 0.0043 | 0.0047 | 0.0075 | 0.0087 | 0.0102 |
| m2_shell_true_shell_v2 | 300 | 3.0409 | 3.3366 | 3.6998 | 4.1628 | 5.0653 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 20.2 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.47 ms vs fairest stock 20.2 ms = **6x**; vs B 605x; vs C 6x; vs 1000 x A (17896 ms) 5151x
- 1000 separate requests: 944 ms total vs 1000 x A = 17896 ms = 18.9x; vs fairest comparator 20 ms = 0.02x
- warm `true`: agent exec p50 3.40 ms, shell v2 p50 3.34 ms
