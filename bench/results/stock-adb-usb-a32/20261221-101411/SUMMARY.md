# 20261221-101411

```
date: 2026-12-21T03:14:12Z
bin: adb label: stock-adb-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-100552
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3631600.66s
host: Apple M2 Pro, loadavg { 4.13 4.75 4.31 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 85.5 | 26.2 | 78.7 | 71.1 | 159.5 | 10 |
| d_exec_out_true | 32.7 | 1.8 | 32.3 | 29.2 | 36.6 | 30 |
| d_getprop | 44.8 | 3.4 | 44.5 | 38.9 | 53.2 | 30 |
| d_pm_list | 91.1 | 4.8 | 90.9 | 83.7 | 99.1 | 10 |
| d_pull_100m | 3841.3 | 148.3 | 3772.5 | 3768.4 | 4106.3 | 5 |
| d_push_1000x4k | 743.6 | 7.7 | 741.9 | 734.4 | 753.9 | 5 |
| d_push_100m | 4669.7 | 15.4 | 4680.3 | 4651.9 | 4682.0 | 5 |
| d_screencap | 687.9 | 12.0 | 683.6 | 673.6 | 714.0 | 10 |
| d_shell_batch50 | 759.8 | 16.4 | 755.5 | 739.3 | 786.4 | 10 |
| d_shell_true | 33.5 | 2.7 | 33.0 | 28.9 | 40.8 | 30 |
| d_shell_x50 | 2408.4 | 48.3 | 2387.6 | 2354.3 | 2468.6 | 5 |
| d_uidump | 2521.9 | 20.8 | 2525.1 | 2492.1 | 2543.2 | 5 |
| h_devices | 12.5 | 0.5 | 12.4 | 11.8 | 13.4 | 30 |
| h_version | 12.1 | 0.4 | 12.0 | 11.7 | 13.1 | 30 |
