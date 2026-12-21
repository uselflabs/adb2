# 20261221-091917

```
date: 2026-12-21T02:19:18Z
bin: adb label: stock-adb-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-091752
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3628306.83s
host: Apple M2 Pro, loadavg { 2.59 4.17 6.05 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 81.7 | 4.5 | 81.6 | 72.7 | 90.3 | 10 |
| d_exec_out_true | 33.6 | 2.0 | 33.5 | 31.1 | 37.4 | 30 |
| d_getprop | 47.9 | 2.6 | 48.2 | 43.5 | 53.1 | 30 |
| d_pm_list | 110.7 | 26.2 | 103.8 | 82.3 | 176.1 | 10 |
| d_pull_100m | 3859.7 | 145.9 | 3794.4 | 3787.0 | 4120.5 | 5 |
| d_push_1000x4k | 761.8 | 7.5 | 760.9 | 752.1 | 773.0 | 5 |
| d_push_100m | 4683.9 | 23.4 | 4686.9 | 4647.6 | 4710.1 | 5 |
| d_screencap | 705.9 | 13.3 | 706.0 | 678.6 | 726.0 | 10 |
| d_shell_batch50 | 749.6 | 21.7 | 747.6 | 712.1 | 790.0 | 10 |
| d_shell_true | 33.5 | 2.1 | 32.5 | 31.0 | 37.7 | 30 |
| d_shell_x50 | 2371.1 | 44.6 | 2346.4 | 2339.1 | 2443.5 | 5 |
| d_uidump | 2562.7 | 36.4 | 2573.2 | 2499.8 | 2593.0 | 5 |
| h_devices | 12.3 | 0.4 | 12.1 | 11.5 | 13.5 | 30 |
| h_version | 11.9 | 0.4 | 11.9 | 11.1 | 12.9 | 30 |
