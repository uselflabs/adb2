# 20261221-031553

```
date: 2026-12-20T20:15:53Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: signoff-emu-20261221-031552
boot_id: f516c4fa-2987-4834-ac55-9bbd39089637
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1997.41s
host: Apple M2 Pro, loadavg { 3.32 4.93 6.66 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 27.2 | 5.3 | 25.2 | 23.9 | 41.0 | 10 |
| d_exec_out_true | 16.3 | 1.5 | 16.0 | 15.0 | 23.6 | 30 |
| d_getprop | 18.5 | 1.0 | 18.3 | 16.8 | 20.5 | 30 |
| d_pm_list | 27.0 | 0.6 | 27.1 | 26.1 | 27.7 | 10 |
| d_pull_100m | 425.8 | 27.6 | 416.1 | 401.7 | 465.5 | 5 |
| d_push_1000x4k | 198.9 | 3.6 | 200.1 | 194.9 | 203.8 | 5 |
| d_push_100m | 196.8 | 14.1 | 193.3 | 185.2 | 220.5 | 5 |
| d_screencap | 582.8 | 11.4 | 578.7 | 570.0 | 602.0 | 10 |
| d_shell_batch50 | 130.6 | 5.0 | 130.0 | 125.7 | 143.9 | 10 |
| d_shell_true | 16.4 | 0.6 | 16.2 | 15.6 | 17.9 | 30 |
| d_shell_x50 | 1035.4 | 108.6 | 992.2 | 960.1 | 1227.1 | 5 |
| d_uidump | 2081.2 | 10.1 | 2076.4 | 2072.7 | 2096.2 | 5 |
| h_devices | 12.3 | 0.6 | 12.3 | 11.6 | 13.9 | 30 |
| h_version | 11.7 | 0.4 | 11.6 | 11.2 | 12.9 | 30 |
