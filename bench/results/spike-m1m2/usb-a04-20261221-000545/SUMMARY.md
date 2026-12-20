# Summary of usb-a04-20261221-000545

date: 2026-12-20T17:05:45Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: USB 2  
serial: <redacted>  server_port: 5146  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.92 5.42 5.23 }  
device: physical / arm64-v8a  
device uptime: 2272283.81 6866237.19  
git branch: HEAD  
git HEAD: 8a0cf2672fdd0972c47238b51d7527aa312f93fa  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 59.90 | 57.32 | 4.3 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 19560.14 | 19584.82 | 0.1 | PASS |
| C: one `adb shell getprop` (dump all), per run | 104.64 | 100.44 | 4.0 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| cold_new_process_1000_names_spawn_to_response | 10 | 126.0860 | 133.8413 | 134.8909 | 134.8909 | 135.1221 |
| cold_new_process_one_getprop_spawn_to_response | 10 | 118.3012 | 123.7655 | 127.2513 | 127.2513 | 129.4933 |
| m1_getprop_1000_names_one_request | 30 | 9.8617 | 13.0307 | 14.9751 | 18.5170 | 29.8324 |
| m1_getprop_1000_separate_requests_total | 5 | 1577.0361 | 1697.6288 | 1880.8117 | 1880.8117 | 1956.4806 |
| m1_getprop_separate_per_request | 5000 | 0.5733 | 1.5358 | 2.0802 | 7.0824 | 17.2727 |
| m2_agent_exec_true | 1000 | 25.4528 | 28.3501 | 30.6152 | 37.3255 | 45.5487 |
| m2_agent_getprop_single | 1000 | 1.0588 | 1.4808 | 2.0250 | 11.6914 | 18.6350 |
| m2_devices | 1000 | 0.0051 | 0.0056 | 0.0077 | 0.0129 | 0.0451 |
| m2_ping | 1000 | 0.0054 | 0.0058 | 0.0085 | 0.0140 | 0.0281 |
| m2_shell_true_shell_v2 | 300 | 23.9417 | 25.9664 | 26.8490 | 27.9854 | 38.1157 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 102.5 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 13.03 ms vs fairest stock 102.5 ms = **8x**; vs B 1502x; vs C 8x; vs 1000 x A (58611 ms) 4498x
- 1000 separate requests: 1698 ms total vs 1000 x A = 58611 ms = 34.5x; vs fairest comparator 103 ms = 0.06x
- warm `true`: agent exec p50 28.35 ms, shell v2 p50 25.97 ms
