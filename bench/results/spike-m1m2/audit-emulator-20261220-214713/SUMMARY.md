# Summary of audit-emulator-20261220-214713

date: 2026-12-20T14:47:13Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP (Pixel_10_b arm64, console 5582), server 5157  
serial: emulator-5582  server_port: 5157  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.77 5.22 5.78 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 1240.71 3998.31  
git branch: HEAD  
git HEAD: 4cfbd805ae55539be41e739f5dcadf2da1042579  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 21.25 | 21.67 | 2.0 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2292.89 | 2324.96 | 1.4 | PASS |
| C: one `adb shell getprop` (dump all), per run | 21.34 | 23.00 | 7.8 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 2.6462 | 3.4279 | 3.8858 | 4.1178 | 4.3714 |
| m1_getprop_1000_separate_requests_total | 5 | 970.7945 | 993.4878 | 1035.6847 | 1035.6847 | 1236.9875 |
| m1_getprop_separate_per_request | 5000 | 0.5183 | 0.9888 | 1.2255 | 2.2677 | 44.3525 |
| m2_agent_exec_true | 1000 | 3.3200 | 4.4350 | 7.4328 | 16.4653 | 68.2555 |
| m2_agent_getprop_single | 1000 | 0.6892 | 1.0350 | 1.2246 | 1.4362 | 1.8427 |
| m2_devices | 1000 | 0.0042 | 0.0050 | 0.0068 | 0.0141 | 0.0242 |
| m2_ping | 1000 | 0.0043 | 0.0047 | 0.0105 | 0.0244 | 0.0382 |
| m2_shell_true_shell_v2 | 300 | 3.2594 | 4.2035 | 4.7590 | 6.4072 | 23.6117 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 22.2 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.47 ms vs fairest stock 22.2 ms = **6x**; vs B 665x; vs C 6x; vs 1000 x A (21458 ms) 6184x
- 1000 separate requests: 993 ms total vs 1000 x A = 21458 ms = 21.6x; vs fairest comparator 22 ms = 0.02x
- warm `true`: agent exec p50 4.43 ms, shell v2 p50 4.20 ms
