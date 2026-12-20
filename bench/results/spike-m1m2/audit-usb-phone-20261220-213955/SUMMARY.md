# Summary of audit-usb-phone-20261220-213955

date: 2026-12-20T14:39:55Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: USB 2.0 (Samsung SM-S928B, Android 17), server 5146  
serial: R5CX90W6V6W  server_port: 5146  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.70 5.76 6.04 }  
device: SM-S928B / android 17 / arm64-v8a  
device uptime: 285684.61 723658.94  
git branch: HEAD  
git HEAD: 4cfbd805ae55539be41e739f5dcadf2da1042579  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 66.90 | 63.80 | 4.6 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 26394.42 | 26335.80 | 0.2 | PASS |
| C: one `adb shell getprop` (dump all), per run | 91.24 | 85.72 | 6.1 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 5.2115 | 6.4095 | 8.2967 | 19.3491 | 21.7695 |
| m1_getprop_1000_separate_requests_total | 5 | 993.0202 | 1077.0468 | 1109.6550 | 1109.6550 | 1143.5353 |
| m1_getprop_separate_per_request | 5000 | 0.5302 | 1.0034 | 1.3602 | 2.2992 | 21.4289 |
| m2_agent_exec_true | 1000 | 21.2276 | 34.7068 | 39.4829 | 42.7895 | 52.1739 |
| m2_agent_getprop_single | 1000 | 0.6103 | 0.9566 | 1.2902 | 2.4504 | 7.9462 |
| m2_devices | 1000 | 0.0045 | 0.0050 | 0.0068 | 0.0149 | 0.0181 |
| m2_ping | 1000 | 0.0040 | 0.0047 | 0.0076 | 0.0143 | 0.0195 |
| m2_shell_true_shell_v2 | 300 | 12.5913 | 36.1993 | 40.5932 | 44.9535 | 55.4881 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 88.5 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 6.48 ms vs fairest stock 88.5 ms = **14x**; vs B 4071x; vs C 14x; vs 1000 x A (65350 ms) 10090x
- 1000 separate requests: 1077 ms total vs 1000 x A = 65350 ms = 60.7x; vs fairest comparator 88 ms = 0.08x
- warm `true`: agent exec p50 34.71 ms, shell v2 p50 36.20 ms
