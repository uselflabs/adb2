# 20261221-144551

```
date: 2026-12-21T07:45:51Z
bin: target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5572
transport: emulator TCP
session: rebase2-20261221-143758-emulator-5572
boot_id: babd24b8-45b4-441c-bfa4-c10b9248d9e8
bin-sha256: 2385aed6e12bd6eabae07a7857aca2b3fc6eba5d14006662dc1016bb9c1c372c
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 978.02s
host: Apple M2 Pro, loadavg { 7.67 9.18 8.79 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 30.8 | 10.8 | 27.9 | 18.9 | 47.2 | 10 |
| d_exec_out_true | 6.1 | 0.5 | 6.1 | 5.4 | 7.5 | 30 |
| d_getprop | 8.8 | 1.0 | 8.7 | 7.8 | 13.1 | 30 |
| d_pm_list | 19.8 | 5.5 | 17.9 | 15.7 | 33.5 | 10 |
| d_pull_100m | 690.0 | 209.8 | 630.2 | 528.7 | 1044.6 | 5 |
| d_push_1000x4k | 225.9 | 17.1 | 216.8 | 210.3 | 247.3 | 5 |
| d_push_100m | 262.6 | 19.8 | 257.6 | 241.6 | 293.8 | 5 |
| d_screencap | 634.8 | 41.9 | 628.6 | 596.4 | 737.0 | 10 |
| d_shell_batch50 | 140.1 | 5.5 | 142.1 | 129.6 | 146.3 | 10 |
| d_shell_true | 7.1 | 0.6 | 7.1 | 6.3 | 8.7 | 30 |
| d_shell_x50 | 487.0 | 27.7 | 495.4 | 450.9 | 514.7 | 5 |
| d_uidump | 2255.1 | 65.4 | 2260.1 | 2172.3 | 2340.0 | 5 |
| h_devices | 2.4 | 0.2 | 2.4 | 2.3 | 2.8 | 30 |
| h_version | 15.3 | 0.8 | 15.5 | 14.1 | 17.5 | 30 |
