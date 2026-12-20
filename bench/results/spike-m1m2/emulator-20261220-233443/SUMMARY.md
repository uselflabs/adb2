# Summary of emulator-20261220-233443

date: 2026-12-20T16:34:43Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.94 4.90 5.32 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 275.00 858.70  
git branch: spike/t13-resident-agent  
git HEAD: 4501a8a0e21d6872d530b81578b84f128abfea19  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 18.51 | 19.10 | 3.2 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2226.86 | 2240.00 | 0.6 | PASS |
| C: one `adb shell getprop` (dump all), per run | 20.73 | 20.60 | 0.6 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| cold_new_process_1000_names_spawn_to_response | 10 | 20.4644 | 22.3446 | 23.4411 | 23.4411 | 23.8122 |
| cold_new_process_one_getprop_spawn_to_response | 10 | 18.0906 | 19.4005 | 20.0524 | 20.0524 | 20.1123 |
| m1_getprop_1000_names_one_request | 30 | 3.1701 | 3.4822 | 3.8259 | 4.0684 | 4.3556 |
| m1_getprop_1000_separate_requests_total | 5 | 937.5406 | 981.9232 | 991.8804 | 991.8804 | 1006.0362 |
| m1_getprop_separate_per_request | 5000 | 0.5210 | 0.9679 | 1.1478 | 1.3193 | 3.4182 |
| m2_agent_exec_true | 1000 | 2.9796 | 3.6207 | 4.0567 | 4.4722 | 4.7180 |
| m2_agent_getprop_single | 1000 | 0.6372 | 0.9551 | 1.1330 | 1.3261 | 17.1460 |
| m2_devices | 1000 | 0.0043 | 0.0050 | 0.0073 | 0.0099 | 0.0167 |
| m2_ping | 1000 | 0.0043 | 0.0046 | 0.0057 | 0.0092 | 0.0254 |
| m2_shell_true_shell_v2 | 300 | 3.1223 | 3.4850 | 3.8914 | 4.4620 | 4.8866 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 20.7 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.48 ms vs fairest stock 20.7 ms = **6x**; vs B 641x; vs C 6x; vs 1000 x A (18804 ms) 5400x
- 1000 separate requests: 982 ms total vs 1000 x A = 18804 ms = 19.2x; vs fairest comparator 21 ms = 0.02x
- warm `true`: agent exec p50 3.62 ms, shell v2 p50 3.49 ms
