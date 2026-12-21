# 20261221-144632

```
date: 2026-12-21T07:46:33Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5572
transport: emulator TCP
session: rebase2-20261221-143758-emulator-5572
boot_id: babd24b8-45b4-441c-bfa4-c10b9248d9e8
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1019.67s
host: Apple M2 Pro, loadavg { 6.36 8.67 8.62 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 29.6 | 2.3 | 28.8 | 27.2 | 35.2 | 10 |
| d_exec_out_true | 20.7 | 2.5 | 19.8 | 17.9 | 27.5 | 30 |
| d_getprop | 23.2 | 1.8 | 22.8 | 20.7 | 28.5 | 30 |
| d_pm_list | 27.4 | 1.1 | 27.6 | 25.5 | 29.6 | 10 |
| d_pull_100m | 459.6 | 31.9 | 451.2 | 422.5 | 502.7 | 5 |
| d_push_1000x4k | 239.1 | 18.9 | 239.3 | 213.1 | 263.6 | 5 |
| d_push_100m | 264.3 | 8.8 | 263.4 | 253.3 | 277.4 | 5 |
| d_screencap | 608.0 | 10.6 | 604.4 | 595.0 | 629.9 | 10 |
| d_shell_batch50 | 147.6 | 7.6 | 147.1 | 138.1 | 157.8 | 10 |
| d_shell_true | 20.9 | 3.1 | 20.7 | 18.0 | 35.4 | 30 |
| d_shell_x50 | 1205.1 | 120.1 | 1196.0 | 1100.7 | 1397.5 | 5 |
| d_uidump | 2176.2 | 37.9 | 2169.5 | 2131.6 | 2236.3 | 5 |
| h_devices | 15.2 | 2.0 | 14.5 | 13.4 | 23.4 | 30 |
| h_version | 14.3 | 1.0 | 13.9 | 12.9 | 17.1 | 30 |
