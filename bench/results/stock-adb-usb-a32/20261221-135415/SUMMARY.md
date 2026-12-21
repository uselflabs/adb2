# 20261221-135415

```
date: 2026-12-21T06:54:16Z
bin: adb label: stock-adb-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: RF8R50RWC5H
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: rebase-20261221-135345-RF8R50RWC5H
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3644804.61s
host: Apple M2 Pro, loadavg { 7.01 5.84 5.82 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 77.5 | 16.9 | 72.0 | 65.5 | 123.5 | 10 |
| d_exec_out_true | 32.3 | 1.4 | 32.0 | 30.5 | 36.5 | 30 |
| d_getprop | 47.6 | 2.9 | 47.9 | 42.5 | 53.1 | 30 |
| d_pm_list | 83.0 | 3.4 | 83.5 | 75.9 | 86.6 | 10 |
| d_pull_100m | 3913.7 | 150.0 | 4005.3 | 3733.9 | 4047.8 | 5 |
| d_push_1000x4k | 745.0 | 6.3 | 742.9 | 738.2 | 752.6 | 5 |
| d_push_100m | 4647.3 | 12.1 | 4653.5 | 4632.8 | 4657.8 | 5 |
| d_screencap | 716.7 | 14.1 | 717.8 | 688.9 | 736.8 | 10 |
| d_shell_batch50 | 757.0 | 12.4 | 757.3 | 731.9 | 776.8 | 10 |
| d_shell_true | 32.2 | 1.6 | 31.8 | 30.5 | 36.9 | 30 |
| d_shell_x50 | 2372.1 | 47.6 | 2383.3 | 2303.7 | 2427.8 | 5 |
| d_uidump | 2498.0 | 53.2 | 2516.2 | 2421.0 | 2544.7 | 5 |
| h_devices | 13.2 | 0.5 | 13.1 | 12.2 | 14.4 | 30 |
| h_version | 12.8 | 0.3 | 12.7 | 12.2 | 13.5 | 30 |
