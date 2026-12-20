# Summary of emulator-20261220-211255

date: 2026-12-20T14:12:55Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP (qemu pipe), arm64, Apple M2 Pro  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 1.85 3.06 4.89 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 2999.39 10673.32  
git branch: spike/t13-resident-agent  
git HEAD: b9f7cd1a6f638a9655610d607fe990575ad89c54  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 20.68 | 18.23 | 11.9 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 2207.23 | 2172.01 | 1.6 | PASS |
| C: one `adb shell getprop` (dump all), per run | 20.05 | 19.74 | 1.6 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 3.0998 | 3.4184 | 3.6983 | 4.7097 | 4.9814 |
| m1_getprop_1000_separate_requests_total | 5 | 935.7093 | 945.5562 | 958.3570 | 958.3570 | 985.3018 |
| m1_getprop_separate_per_request | 5000 | 0.5618 | 0.9499 | 1.1056 | 1.2550 | 2.3162 |
| m2_agent_exec_true | 1000 | 2.9739 | 3.4523 | 3.7984 | 4.2344 | 4.5804 |
| m2_agent_getprop_single | 1000 | 0.6642 | 0.9661 | 1.1170 | 1.2896 | 1.4126 |
| m2_devices | 1000 | 0.0047 | 0.0050 | 0.0053 | 0.0107 | 0.0178 |
| m2_ping | 1000 | 0.0040 | 0.0047 | 0.0072 | 0.0139 | 0.0265 |
| m2_shell_true_shell_v2 | 300 | 3.0559 | 3.4620 | 3.8306 | 4.2999 | 4.6044 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 19.9 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.43 ms vs fairest stock 19.9 ms = **6x**; vs B 638x; vs C 6x; vs 1000 x A (19450 ms) 5670x
- 1000 separate requests: 946 ms total vs 1000 x A = 19450 ms = 20.6x; vs fairest comparator 20 ms = 0.02x
- warm `true`: agent exec p50 3.45 ms, shell v2 p50 3.46 ms
