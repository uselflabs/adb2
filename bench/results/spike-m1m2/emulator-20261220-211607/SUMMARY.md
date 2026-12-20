# Summary of emulator-20261220-211607

date: 2026-12-20T14:16:07Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP (qemu pipe), arm64, Apple M2 Pro  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 3.81 3.41 4.65 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 3191.23 11391.60  
git branch: spike/t13-resident-agent  
git HEAD: 6658e3344ea349b4dfba0bc199a45d5ac1d7f990  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 17.74 | 18.22 | 2.7 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2125.38 | 2162.13 | 1.7 | PASS |
| C: one `adb shell getprop` (dump all), per run | 19.71 | 19.87 | 0.8 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 2.7681 | 3.4121 | 3.9135 | 4.0532 | 4.3545 |
| m1_getprop_1000_separate_requests_total | 5 | 929.4068 | 945.5871 | 955.7842 | 955.7842 | 959.2517 |
| m1_getprop_separate_per_request | 5000 | 0.5061 | 0.9471 | 1.0842 | 1.2132 | 1.5411 |
| m2_agent_exec_true | 1000 | 3.0182 | 3.4290 | 3.7788 | 4.2085 | 13.4061 |
| m2_agent_getprop_single | 1000 | 0.6193 | 0.9673 | 1.0968 | 1.2386 | 1.4757 |
| m2_devices | 1000 | 0.0046 | 0.0048 | 0.0051 | 0.0090 | 0.0122 |
| m2_ping | 1000 | 0.0039 | 0.0047 | 0.0074 | 0.0100 | 0.0173 |
| m2_shell_true_shell_v2 | 300 | 3.0631 | 3.4174 | 3.7775 | 4.2604 | 4.4697 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 19.8 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.42 ms vs fairest stock 19.8 ms = **6x**; vs B 627x; vs C 6x; vs 1000 x A (17984 ms) 5259x
- 1000 separate requests: 946 ms total vs 1000 x A = 17984 ms = 19.0x; vs fairest comparator 20 ms = 0.02x
- warm `true`: agent exec p50 3.43 ms, shell v2 p50 3.42 ms
