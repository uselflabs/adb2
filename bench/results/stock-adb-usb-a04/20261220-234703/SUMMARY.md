# 20261220-234703

```
date: 2026-12-20T16:47:04Z
bin: adb label: stock-adb-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: a04-20261220-231949
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2271162.76s
host: Apple M2 Pro, loadavg { 1.53 3.93 4.79 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 108.3 | 6.9 | 110.1 | 98.6 | 120.8 | 10 |
| d_exec_out_true | 43.8 | 2.3 | 43.3 | 41.4 | 54.4 | 30 |
| d_getprop | 59.0 | 1.5 | 59.3 | 56.2 | 61.9 | 30 |
| d_pm_list | 104.9 | 4.8 | 106.9 | 96.8 | 111.0 | 10 |
| d_pull_100m | 4065.7 | 256.1 | 4219.9 | 3778.7 | 4276.1 | 5 |
| d_push_1000x4k | 2536.4 | 9.9 | 2534.4 | 2526.9 | 2553.2 | 5 |
| d_push_100m | 3068.7 | 8.9 | 3065.3 | 3059.5 | 3082.6 | 5 |
| d_screencap | 891.0 | 24.3 | 897.4 | 835.3 | 912.5 | 10 |
| d_shell_batch50 | 1030.1 | 14.3 | 1033.0 | 994.3 | 1044.3 | 10 |
| d_shell_true | 41.4 | 1.5 | 41.7 | 38.3 | 44.8 | 30 |
| d_shell_x50 | 2957.7 | 22.9 | 2951.7 | 2925.9 | 2984.6 | 5 |
| d_uidump | 2999.0 | 44.3 | 3019.4 | 2922.0 | 3028.3 | 5 |
| h_devices | 12.8 | 0.6 | 12.8 | 11.6 | 14.9 | 30 |
| h_version | 12.2 | 0.6 | 12.2 | 11.2 | 13.3 | 30 |
