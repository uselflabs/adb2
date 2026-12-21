# 20261221-092337

```
date: 2026-12-21T02:23:38Z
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
uptime: 3628566.92s
host: Apple M2 Pro, loadavg { 3.78 3.35 5.13 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 70.7 | 5.1 | 68.8 | 64.3 | 78.9 | 10 |
| d_exec_out_true | 33.1 | 2.1 | 32.0 | 30.0 | 36.8 | 30 |
| d_getprop | 46.4 | 3.1 | 45.9 | 41.1 | 52.5 | 30 |
| d_pm_list | 102.1 | 9.0 | 101.4 | 87.7 | 117.7 | 10 |
| d_pull_100m | 4074.6 | 169.9 | 4153.0 | 3771.6 | 4163.9 | 5 |
| d_push_1000x4k | 753.3 | 3.3 | 753.4 | 749.0 | 758.2 | 5 |
| d_push_100m | 4664.5 | 10.3 | 4669.3 | 4650.7 | 4675.3 | 5 |
| d_screencap | 715.1 | 17.0 | 714.4 | 690.4 | 739.8 | 10 |
| d_shell_batch50 | 763.0 | 22.8 | 757.6 | 727.1 | 794.2 | 10 |
| d_shell_true | 31.7 | 1.5 | 31.6 | 29.2 | 35.8 | 30 |
| d_shell_x50 | 2320.1 | 63.5 | 2311.7 | 2229.3 | 2396.9 | 5 |
| d_uidump | 2564.4 | 20.2 | 2566.6 | 2535.1 | 2590.6 | 5 |
| h_devices | 13.1 | 0.4 | 13.1 | 12.5 | 14.0 | 30 |
| h_version | 12.6 | 0.4 | 12.6 | 12.1 | 13.6 | 30 |
