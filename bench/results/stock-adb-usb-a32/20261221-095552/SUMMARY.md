# 20261221-095552

```
date: 2026-12-21T02:55:52Z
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
uptime: 3630501.34s
host: Apple M2 Pro, loadavg { 3.56 4.10 4.14 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 71.3 | 4.5 | 70.6 | 65.1 | 79.4 | 10 |
| d_exec_out_true | 36.7 | 2.6 | 36.7 | 30.9 | 40.8 | 30 |
| d_getprop | 47.3 | 2.6 | 46.9 | 42.6 | 53.0 | 30 |
| d_pm_list | 95.8 | 6.3 | 95.7 | 86.1 | 109.3 | 10 |
| d_pull_100m | 3851.4 | 157.7 | 3781.2 | 3773.6 | 4133.3 | 5 |
| d_push_1000x4k | 748.6 | 5.8 | 750.3 | 739.1 | 753.2 | 5 |
| d_push_100m | 4702.1 | 41.5 | 4692.4 | 4644.0 | 4749.4 | 5 |
| d_screencap | 706.5 | 19.2 | 705.4 | 678.1 | 737.3 | 10 |
| d_shell_batch50 | 761.3 | 20.2 | 758.9 | 726.4 | 794.9 | 10 |
| d_shell_true | 34.1 | 2.3 | 33.8 | 31.2 | 40.7 | 30 |
| d_shell_x50 | 2375.0 | 95.1 | 2422.6 | 2259.0 | 2465.1 | 5 |
| d_uidump | 2536.1 | 24.5 | 2534.8 | 2513.7 | 2576.8 | 5 |
| h_devices | 12.5 | 0.4 | 12.6 | 11.5 | 13.4 | 30 |
| h_version | 12.2 | 0.9 | 11.9 | 11.3 | 15.8 | 30 |
