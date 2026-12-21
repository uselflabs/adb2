# 20261221-144159

```
date: 2026-12-21T07:42:00Z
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
uptime: 746.34s
host: Apple M2 Pro, loadavg { 6.65 9.30 8.62 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 30.0 | 1.4 | 29.5 | 28.8 | 33.1 | 10 |
| d_exec_out_true | 49.8 | 31.6 | 41.3 | 20.5 | 125.3 | 30 |
| d_getprop | 29.0 | 6.7 | 26.3 | 21.2 | 56.0 | 30 |
| d_pm_list | 27.1 | 1.0 | 27.4 | 24.8 | 28.1 | 10 |
| d_pull_100m | 491.9 | 44.4 | 501.1 | 430.6 | 548.6 | 5 |
| d_push_1000x4k | 231.1 | 18.0 | 223.8 | 217.7 | 262.5 | 5 |
| d_push_100m | 231.7 | 5.6 | 229.0 | 226.9 | 240.9 | 5 |
| d_screencap | 825.8 | 367.5 | 680.3 | 618.0 | 1797.1 | 10 |
| d_shell_batch50 | 153.5 | 3.6 | 152.6 | 150.5 | 161.9 | 10 |
| d_shell_true | 20.3 | 1.5 | 20.2 | 18.1 | 24.4 | 30 |
| d_shell_x50 | 1432.0 | 303.6 | 1428.8 | 1146.7 | 1911.1 | 5 |
| d_uidump | 2099.5 | 26.6 | 2095.0 | 2074.2 | 2129.6 | 5 |
| h_devices | 15.5 | 1.2 | 15.2 | 13.6 | 18.8 | 30 |
| h_version | 17.3 | 3.8 | 16.7 | 13.2 | 31.0 | 30 |
