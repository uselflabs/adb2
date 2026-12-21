# 20261221-095903

```
date: 2026-12-21T02:59:04Z
bin: target/release/adb2 label: adb2-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-095251
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: f7792de56e67f13741d797272281a1297b3b6b3191599d499062d3e91613a034
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3630692.58s
host: Apple M2 Pro, loadavg { 1.37 2.82 3.58 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 79.4 | 37.2 | 65.9 | 57.5 | 182.5 | 10 |
| d_exec_out_true | 21.4 | 1.7 | 21.4 | 17.6 | 24.5 | 30 |
| d_getprop | 34.1 | 2.8 | 33.8 | 29.3 | 38.9 | 30 |
| d_pm_list | 77.2 | 7.6 | 75.5 | 69.6 | 96.8 | 10 |
| d_pull_100m | 3790.6 | 1.8 | 3790.2 | 3788.3 | 3793.1 | 5 |
| d_push_1000x4k | 759.1 | 10.3 | 754.4 | 750.7 | 774.7 | 5 |
| d_push_100m | 4667.0 | 17.3 | 4672.6 | 4637.0 | 4681.7 | 5 |
| d_screencap | 683.9 | 18.0 | 682.9 | 656.8 | 718.9 | 10 |
| d_shell_batch50 | 751.3 | 16.2 | 753.8 | 722.3 | 773.6 | 10 |
| d_shell_true | 20.8 | 1.7 | 20.1 | 18.6 | 24.9 | 30 |
| d_shell_x50 | 1783.4 | 83.3 | 1811.8 | 1641.2 | 1850.5 | 5 |
| d_uidump | 2519.7 | 18.2 | 2508.7 | 2506.2 | 2548.6 | 5 |
| h_devices | 2.3 | 0.2 | 2.2 | 2.0 | 2.9 | 30 |
| h_version | 13.7 | 0.6 | 13.6 | 12.8 | 15.0 | 30 |
