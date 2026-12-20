# Summary of emulator-20261220-205743

date: 2026-12-20T13:57:43Z  
session: 01Fmt95Bv4SPvXtVJ9DCuSef  
transport: emulator TCP (qemu pipe), arm64, Apple M2 Pro  
serial: emulator-5568  server_port: 5155  
boot_id(host): 3420EFE0-80B3-475F-9796-1D06B2D670C0  
loadavg(host, at start): { 2.44 3.84 7.93 }  
device: sdk_gphone64_arm64 / android 17 / arm64-v8a  
device uptime: 2086.99 7177.42  
git branch: spike/t13-resident-agent  
git HEAD: a5f9a9e70c239f50cad5de41aa5afa361c31222b  (tracked files modified: 0)  
stock adb: Android Debug Bridge version 1.0.41

## Stock adb, same session (median, ms)

| comparator | before | after | drift % | gate (<= 15%) |
|---|---:|---:|---:|---|
| A: 50 sequential `adb shell getprop X`, per call | 19.32 | 19.13 | 0.9 | PASS |
| B: one `adb shell` loop of 1000 getprop, per run | 1271.60 | 1241.55 | 2.4 | PASS |
| C: one `adb shell getprop` (dump all), per run | 21.39 | 21.71 | 1.5 | PASS |

Run validity (all drift gates): **VALID**

## adb2 end to end through `serve --stdio` (ms)

| case | n | min | p50 | p90 | p99 | max |
|---|---:|---:|---:|---:|---:|---:|
| m1_getprop_1000_names_one_request | 30 | 3.0055 | 3.6502 | 5.4605 | 5.6469 | 5.8401 |
| m1_getprop_1000_separate_requests_total | 5 | 1037.2529 | 1061.8671 | 1065.2307 | 1065.2307 | 1094.3711 |
| m1_getprop_separate_per_request | 5000 | 0.5130 | 1.0135 | 1.2749 | 2.0525 | 4.4437 |
| m2_agent_exec_true | 1000 | 3.1289 | 3.5985 | 4.1326 | 5.3575 | 7.9447 |
| m2_agent_getprop_single | 1000 | 0.6530 | 1.0179 | 1.2960 | 2.3268 | 3.4446 |
| m2_devices | 1000 | 0.0048 | 0.0053 | 0.0088 | 0.0155 | 0.0313 |
| m2_ping | 1000 | 0.0043 | 0.0046 | 0.0057 | 0.0132 | 0.0180 |
| m2_shell_true_shell_v2 | 300 | 2.9655 | 3.4176 | 4.3649 | 6.5578 | 16.1615 |

Fairest stock comparator for reading 1000 properties: min(B, C) = 21.6 ms (C).

## Ratios (stock / adb2, medians)

- 1000 different props, one request: 3.65 ms vs fairest stock 21.6 ms = **6x**; vs B 344x; vs C 6x; vs 1000 x A (19224 ms) 5266x
- 1000 separate requests: 1062 ms total vs 1000 x A = 19224 ms = 18.1x; vs fairest comparator 22 ms = 0.02x
- warm `true`: agent exec p50 3.60 ms, shell v2 p50 3.42 ms
