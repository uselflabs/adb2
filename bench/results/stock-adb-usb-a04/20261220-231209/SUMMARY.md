# 20261220-231209

```
date: 2026-12-20T16:12:12Z
bin: adb label: stock-adb-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: a04-20261220-231209
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2269071.28s
host: Apple M2 Pro, loadavg { 3.43 4.62 5.11 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 110.5 | 6.9 | 110.8 | 100.3 | 123.0 | 10 |
| d_exec_out_true | 38.7 | 0.9 | 38.6 | 36.3 | 41.4 | 30 |
| d_getprop | 53.6 | 2.4 | 53.1 | 50.5 | 62.1 | 30 |
| d_pm_list | 93.0 | 2.7 | 93.9 | 88.0 | 95.8 | 10 |
| d_pull_100m | 3964.6 | 211.3 | 4110.0 | 3729.6 | 4131.2 | 5 |
| d_push_1000x4k | 2516.7 | 26.3 | 2526.4 | 2473.7 | 2542.4 | 5 |
| d_push_100m | 3314.3 | 430.7 | 3044.9 | 3009.8 | 3998.0 | 5 |
| d_screencap | 847.1 | 34.3 | 838.3 | 806.8 | 896.2 | 10 |
| d_shell_batch50 | 1010.4 | 27.9 | 1015.5 | 933.4 | 1031.1 | 10 |
| d_shell_true | 37.8 | 1.4 | 37.9 | 35.2 | 41.2 | 30 |
| d_shell_x50 | 2702.7 | 23.1 | 2696.1 | 2677.5 | 2739.5 | 5 |
| d_uidump | 2980.6 | 50.2 | 2988.5 | 2931.9 | 3050.6 | 5 |
| h_devices | 13.4 | 0.7 | 13.5 | 12.4 | 15.0 | 30 |
| h_version | 13.0 | 0.5 | 13.2 | 11.9 | 14.0 | 30 |
