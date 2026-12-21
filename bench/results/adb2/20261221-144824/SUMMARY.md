# 20261221-144824

```
date: 2026-12-21T07:48:25Z
bin: target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5572
transport: emulator TCP
session: rebase2-20261221-144738-emulator-5572
boot_id: babd24b8-45b4-441c-bfa4-c10b9248d9e8
bin-sha256: 2385aed6e12bd6eabae07a7857aca2b3fc6eba5d14006662dc1016bb9c1c372c
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1131.45s
host: Apple M2 Pro, loadavg { 6.32 7.92 8.33 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 17.5 | 2.3 | 16.7 | 14.9 | 21.0 | 10 |
| d_exec_out_true | 6.4 | 0.7 | 6.3 | 5.4 | 8.0 | 30 |
| d_getprop | 9.2 | 0.9 | 9.2 | 8.0 | 11.5 | 30 |
| d_pm_list | 17.4 | 2.7 | 16.6 | 15.0 | 23.8 | 10 |
| d_pull_100m | 427.9 | 36.5 | 428.3 | 378.9 | 467.7 | 5 |
| d_push_1000x4k | 212.4 | 4.2 | 211.8 | 207.3 | 219.0 | 5 |
| d_push_100m | 295.0 | 180.0 | 211.2 | 194.7 | 615.6 | 5 |
| d_screencap | 611.7 | 57.0 | 587.8 | 563.3 | 747.8 | 10 |
| d_shell_batch50 | 150.6 | 20.7 | 142.7 | 135.6 | 203.0 | 10 |
| d_shell_true | 7.6 | 1.2 | 7.4 | 5.9 | 11.2 | 30 |
| d_shell_x50 | 532.7 | 28.9 | 540.5 | 491.9 | 567.5 | 5 |
| d_uidump | 2098.2 | 28.8 | 2107.1 | 2054.4 | 2122.9 | 5 |
| h_devices | 2.7 | 0.3 | 2.7 | 2.4 | 3.7 | 30 |
| h_version | 17.7 | 1.2 | 17.8 | 15.4 | 20.6 | 30 |
