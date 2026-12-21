# 20261221-092129

```
date: 2026-12-21T02:21:29Z
bin: target/release/adb2 label: adb2-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-091752
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: f7792de56e67f13741d797272281a1297b3b6b3191599d499062d3e91613a034
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3628438.13s
host: Apple M2 Pro, loadavg { 1.57 3.22 5.40 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 70.6 | 7.2 | 68.8 | 61.0 | 86.3 | 10 |
| d_exec_out_true | 26.6 | 3.2 | 27.0 | 20.0 | 32.0 | 30 |
| d_getprop | 39.9 | 3.6 | 40.7 | 32.9 | 46.2 | 30 |
| d_pm_list | 80.5 | 4.5 | 79.8 | 72.9 | 86.8 | 10 |
| d_pull_100m | 4023.7 | 207.7 | 4160.4 | 3791.4 | 4183.5 | 5 |
| d_push_1000x4k | 801.0 | 58.4 | 775.5 | 764.4 | 903.2 | 5 |
| d_push_100m | 4687.5 | 16.7 | 4684.2 | 4669.2 | 4707.5 | 5 |
| d_screencap | 685.9 | 16.1 | 683.3 | 663.1 | 722.3 | 10 |
| d_shell_batch50 | 729.1 | 29.4 | 727.0 | 693.4 | 778.5 | 10 |
| d_shell_true | 25.2 | 3.7 | 25.7 | 18.9 | 32.3 | 30 |
| d_shell_x50 | 2041.8 | 65.2 | 2022.7 | 1958.4 | 2109.8 | 5 |
| d_uidump | 2516.9 | 33.6 | 2523.3 | 2476.6 | 2556.4 | 5 |
| h_devices | 2.3 | 0.1 | 2.2 | 2.1 | 2.7 | 30 |
| h_version | 14.1 | 0.7 | 14.3 | 13.1 | 15.3 | 30 |
