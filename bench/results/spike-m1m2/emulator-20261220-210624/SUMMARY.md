# Summary of emulator-20261220-210624

date: 2026-12-20T14:06:24Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP (qemu pipe), arm64, Apple M2 Pro  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 2.23 3.12 5.77 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 2608.95 9182.81  
git branch: spike/t13-resident-agent  
git HEAD: 9e8f4fe753e47183806c5e53a3b35698d1e44e7d  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 21.78 | 18.98 | 12.9 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2227.07 | 2248.60 | 1.0 | PASS |
| C: one `adb shell getprop` (dump all), per run | 20.71 | 21.67 | 4.6 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 2.9818 | 3.5676 | 4.0198 | 4.0950 | 4.1457 |
| m1_getprop_1000_separate_requests_total | 5 | 1004.2443 | 1025.8779 | 1028.4299 | 1028.4299 | 1033.4967 |
| m1_getprop_separate_per_request | 5000 | 0.5386 | 1.0105 | 1.1887 | 1.3784 | 3.3958 |
| m2_agent_exec_true | 1000 | 3.1198 | 3.6563 | 4.0542 | 4.4303 | 4.7023 |
| m2_agent_getprop_single | 1000 | 0.5554 | 0.9799 | 1.1582 | 1.3244 | 1.4468 |
| m2_devices | 1000 | 0.0050 | 0.0053 | 0.0063 | 0.0091 | 0.0174 |
| m2_ping | 1000 | 0.0040 | 0.0047 | 0.0075 | 0.0112 | 0.0188 |
| m2_shell_true_shell_v2 | 300 | 3.0854 | 3.5673 | 3.9545 | 4.6324 | 5.8620 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 21.2 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.57 ms vs fairest stock 21.2 ms = **6x**; vs B 627x; vs C 6x; vs 1000 x A (20381 ms) 5706x
- 1000 separate requests: 1026 ms total vs 1000 x A = 20381 ms = 19.9x; vs fairest comparator 21 ms = 0.02x
- warm `true`: agent exec p50 3.66 ms, shell v2 p50 3.57 ms
