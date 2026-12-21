# 20261221-144903

```
date: 2026-12-21T07:49:04Z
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
uptime: 1170.59s
host: Apple M2 Pro, loadavg { 7.53 8.06 8.36 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 27.9 | 2.3 | 27.2 | 25.2 | 32.4 | 10 |
| d_exec_out_true | 18.0 | 0.8 | 17.8 | 16.1 | 19.4 | 30 |
| d_getprop | 20.3 | 0.9 | 20.1 | 18.6 | 22.7 | 30 |
| d_pm_list | 26.9 | 0.9 | 26.7 | 25.8 | 28.5 | 10 |
| d_pull_100m | 454.8 | 23.5 | 469.2 | 428.0 | 474.6 | 5 |
| d_push_1000x4k | 210.6 | 2.9 | 211.7 | 206.3 | 213.8 | 5 |
| d_push_100m | 193.8 | 6.6 | 195.2 | 183.1 | 200.7 | 5 |
| d_screencap | 601.8 | 14.4 | 601.4 | 584.3 | 630.8 | 10 |
| d_shell_batch50 | 141.5 | 4.8 | 140.9 | 136.3 | 152.2 | 10 |
| d_shell_true | 20.5 | 10.7 | 18.5 | 17.2 | 77.1 | 30 |
| d_shell_x50 | 1044.3 | 6.6 | 1046.8 | 1035.8 | 1052.4 | 5 |
| d_uidump | 2063.8 | 19.6 | 2063.8 | 2040.9 | 2088.9 | 5 |
| h_devices | 13.3 | 0.5 | 13.3 | 12.4 | 14.5 | 30 |
| h_version | 13.1 | 0.7 | 13.1 | 12.0 | 14.4 | 30 |
