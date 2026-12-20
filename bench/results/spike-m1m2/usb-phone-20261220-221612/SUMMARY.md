# Summary of usb-phone-20261220-221612

date: 2026-12-20T15:16:12Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: USB 2.0 (Samsung SM-S928B, Android 17)  
serial: <serial redacted>  server_port: 5146  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.89 3.48 3.46 }  
device: SM-S928B / android 17 / arm64-v8a  
device uptime: 287861.93 739306.30  
git branch: spike/t13-resident-agent  
git HEAD: fc7c7dab974c359c679d93c0d02771738618b581  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 67.27 | 66.02 | 1.9 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 26250.21 | 25662.70 | 2.2 | PASS |
| C: one `adb shell getprop` (dump all), per run | 90.13 | 91.44 | 1.5 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| cold_new_process_1000_names_spawn_to_response | 10 | 58.5908 | 64.5528 | 75.5588 | 75.5588 | 77.6277 |
| cold_new_process_one_getprop_spawn_to_response | 10 | 47.8525 | 59.3678 | 63.6921 | 63.6921 | 65.2395 |
| m1_getprop_1000_names_one_request | 30 | 4.9155 | 7.0743 | 8.8751 | 13.5958 | 13.9874 |
| m1_getprop_1000_separate_requests_total | 5 | 1120.5933 | 1200.3228 | 1217.1711 | 1217.1711 | 1221.7192 |
| m1_getprop_separate_per_request | 5000 | 0.6159 | 1.1151 | 1.4520 | 2.3865 | 7.9333 |
| m2_agent_exec_true | 1000 | 12.7477 | 35.5185 | 39.5339 | 42.3567 | 45.3035 |
| m2_agent_getprop_single | 1000 | 0.7439 | 1.1817 | 1.4512 | 2.6199 | 15.3323 |
| m2_devices | 1000 | 0.0067 | 0.0105 | 0.0192 | 0.0303 | 0.0643 |
| m2_ping | 1000 | 0.0085 | 0.0119 | 0.0197 | 0.0320 | 0.0998 |
| m2_shell_true_shell_v2 | 300 | 22.6075 | 35.3316 | 39.8170 | 43.8491 | 56.0696 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 90.8 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 7.07 ms vs fairest stock 90.8 ms = **13x**; vs B 3669x; vs C 13x; vs 1000 x A (66645 ms) 9420x
- 1000 separate requests: 1200 ms total vs 1000 x A = 66645 ms = 55.5x; vs fairest comparator 91 ms = 0.08x
- warm `true`: agent exec p50 35.52 ms, shell v2 p50 35.33 ms
