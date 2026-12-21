# 20261221-135829

```
date: 2026-12-21T06:58:30Z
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
uptime: 3645058.98s
host: Apple M2 Pro, loadavg { 2.70 4.49 5.23 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 84.2 | 24.8 | 74.5 | 68.9 | 152.1 | 10 |
| d_exec_out_true | 32.3 | 1.6 | 31.9 | 29.6 | 37.4 | 30 |
| d_getprop | 45.4 | 3.1 | 44.6 | 40.7 | 53.9 | 30 |
| d_pm_list | 88.2 | 13.0 | 87.1 | 74.5 | 120.5 | 10 |
| d_pull_100m | 4003.9 | 5.0 | 4002.9 | 4000.1 | 4012.5 | 5 |
| d_push_1000x4k | 744.8 | 6.6 | 744.8 | 734.4 | 752.4 | 5 |
| d_push_100m | 4614.2 | 10.2 | 4613.4 | 4602.8 | 4630.3 | 5 |
| d_screencap | 715.7 | 9.7 | 719.6 | 700.1 | 726.6 | 10 |
| d_shell_batch50 | 749.4 | 18.2 | 749.3 | 724.6 | 787.7 | 10 |
| d_shell_true | 32.1 | 0.8 | 32.0 | 30.9 | 34.4 | 30 |
| d_shell_x50 | 2300.4 | 27.9 | 2300.5 | 2270.9 | 2344.8 | 5 |
| d_uidump | 2449.4 | 66.9 | 2446.6 | 2363.0 | 2530.3 | 5 |
| h_devices | 14.4 | 0.9 | 14.2 | 13.3 | 16.7 | 30 |
| h_version | 13.6 | 0.4 | 13.7 | 12.7 | 14.4 | 30 |
