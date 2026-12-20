# Summary of usb-phone-20261220-211641

date: 2026-12-20T14:16:41Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: USB 2.0 (Samsung SM-S928B, Android 17), server 5146  
serial: <serial redacted>  server_port: 5146  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.71 3.43 4.62 }  
device: SM-S928B / android 17 / arm64-v8a  
device uptime: 284290.92 713462.65  
git branch: spike/t13-resident-agent  
git HEAD: 6658e3344ea349b4dfba0bc199a45d5ac1d7f990  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 66.58 | 68.44 | 2.8 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 25934.62 | 25740.14 | 0.7 | PASS |
| C: one `adb shell getprop` (dump all), per run | 90.92 | 95.13 | 4.6 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 6.3407 | 7.7637 | 11.7431 | 17.9940 | 19.2085 |
| m1_getprop_1000_separate_requests_total | 5 | 1137.6718 | 1210.4639 | 1219.9355 | 1219.9355 | 1302.5270 |
| m1_getprop_separate_per_request | 5000 | 0.6063 | 1.1028 | 1.5222 | 3.0199 | 20.0152 |
| m2_agent_exec_true | 1000 | 11.4481 | 35.1392 | 39.3420 | 42.1457 | 45.0981 |
| m2_agent_getprop_single | 1000 | 0.6665 | 1.0975 | 1.5160 | 3.0908 | 6.5700 |
| m2_devices | 1000 | 0.0061 | 0.0109 | 0.0177 | 0.0564 | 0.0942 |
| m2_ping | 1000 | 0.0087 | 0.0096 | 0.0166 | 0.0293 | 0.1424 |
| m2_shell_true_shell_v2 | 300 | 21.8032 | 35.5899 | 39.6187 | 42.8384 | 43.6382 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 93.0 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 7.81 ms vs fairest stock 93.0 ms = **12x**; vs B 3308x; vs C 12x; vs 1000 x A (67514 ms) 8643x
- 1000 separate requests: 1210 ms total vs 1000 x A = 67514 ms = 55.8x; vs fairest comparator 93 ms = 0.08x
- warm `true`: agent exec p50 35.14 ms, shell v2 p50 35.59 ms
