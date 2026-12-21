# 20261221-100108

```
date: 2026-12-21T03:01:09Z
bin: adb label: stock-adb-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-095251
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3630817.62s
host: Apple M2 Pro, loadavg { 4.70 3.53 3.76 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 75.9 | 5.2 | 75.7 | 67.4 | 82.4 | 10 |
| d_exec_out_true | 33.5 | 2.4 | 33.5 | 30.2 | 38.8 | 30 |
| d_getprop | 43.5 | 2.4 | 43.2 | 40.5 | 50.5 | 30 |
| d_pm_list | 97.1 | 10.8 | 95.6 | 82.3 | 120.4 | 10 |
| d_pull_100m | 3879.8 | 150.2 | 3781.3 | 3759.5 | 4061.8 | 5 |
| d_push_1000x4k | 754.6 | 4.1 | 754.9 | 748.4 | 759.2 | 5 |
| d_push_100m | 4714.7 | 11.2 | 4709.7 | 4705.1 | 4729.9 | 5 |
| d_screencap | 689.2 | 7.5 | 690.4 | 676.5 | 698.3 | 10 |
| d_shell_batch50 | 745.2 | 19.3 | 746.3 | 704.6 | 766.5 | 10 |
| d_shell_true | 34.5 | 3.0 | 33.4 | 30.9 | 42.3 | 30 |
| d_shell_x50 | 2425.8 | 48.5 | 2418.6 | 2375.4 | 2506.3 | 5 |
| d_uidump | 2549.1 | 8.3 | 2549.6 | 2536.8 | 2559.9 | 5 |
| h_devices | 13.0 | 0.6 | 12.9 | 12.1 | 14.7 | 30 |
| h_version | 12.4 | 0.5 | 12.1 | 11.6 | 13.5 | 30 |
