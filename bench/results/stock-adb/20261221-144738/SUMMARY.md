# 20261221-144738

```
date: 2026-12-21T07:47:38Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5572
transport: emulator TCP
session: rebase2-20261221-144738-emulator-5572
boot_id: babd24b8-45b4-441c-bfa4-c10b9248d9e8
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1085.09s
host: Apple M2 Pro, loadavg { 5.97 8.12 8.42 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 35.1 | 7.6 | 33.0 | 28.7 | 53.8 | 10 |
| d_exec_out_true | 22.8 | 3.5 | 21.9 | 19.8 | 38.2 | 30 |
| d_getprop | 24.8 | 1.9 | 24.3 | 22.5 | 30.3 | 30 |
| d_pm_list | 31.0 | 2.0 | 31.3 | 28.3 | 34.8 | 10 |
| d_pull_100m | 616.6 | 237.2 | 582.3 | 405.5 | 1009.5 | 5 |
| d_push_1000x4k | 227.5 | 35.5 | 210.0 | 205.4 | 289.7 | 5 |
| d_push_100m | 210.3 | 14.9 | 205.5 | 195.1 | 231.1 | 5 |
| d_screencap | 645.8 | 28.4 | 648.3 | 596.4 | 696.4 | 10 |
| d_shell_batch50 | 169.9 | 9.1 | 170.8 | 155.0 | 184.7 | 10 |
| d_shell_true | 22.4 | 2.6 | 21.4 | 19.2 | 27.8 | 30 |
| d_shell_x50 | 1179.3 | 24.9 | 1175.8 | 1149.6 | 1218.8 | 5 |
| d_uidump | 2129.4 | 32.3 | 2142.2 | 2091.4 | 2169.6 | 5 |
| h_devices | 14.8 | 1.1 | 14.6 | 13.4 | 18.8 | 30 |
| h_version | 14.0 | 0.9 | 14.1 | 12.4 | 16.7 | 30 |
