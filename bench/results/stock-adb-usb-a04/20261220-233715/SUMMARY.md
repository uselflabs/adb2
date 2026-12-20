# 20261220-233715

```
date: 2026-12-20T16:37:15Z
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
uptime: 2270574.64s
host: Apple M2 Pro, loadavg { 2.23 3.80 4.80 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 102.8 | 4.4 | 103.1 | 95.2 | 109.7 | 10 |
| d_exec_out_true | 42.4 | 1.2 | 42.3 | 39.7 | 44.3 | 30 |
| d_getprop | 57.8 | 1.7 | 57.9 | 53.6 | 61.5 | 30 |
| d_pm_list | 96.7 | 3.6 | 97.8 | 88.6 | 101.0 | 10 |
| d_pull_100m | 3934.9 | 264.9 | 3747.9 | 3743.9 | 4294.6 | 5 |
| d_push_1000x4k | 2523.5 | 31.7 | 2534.4 | 2467.9 | 2547.8 | 5 |
| d_push_100m | 3109.3 | 99.7 | 3089.2 | 3004.2 | 3275.0 | 5 |
| d_screencap | 873.9 | 36.6 | 886.2 | 805.3 | 909.1 | 10 |
| d_shell_batch50 | 1034.9 | 17.2 | 1030.8 | 1012.0 | 1066.3 | 10 |
| d_shell_true | 39.4 | 2.3 | 38.9 | 36.2 | 44.1 | 30 |
| d_shell_x50 | 2814.1 | 109.8 | 2789.5 | 2717.6 | 2978.5 | 5 |
| d_uidump | 2984.4 | 70.0 | 2992.3 | 2902.8 | 3057.2 | 5 |
| h_devices | 12.7 | 0.2 | 12.7 | 12.3 | 13.2 | 30 |
| h_version | 12.5 | 0.4 | 12.5 | 11.8 | 13.2 | 30 |
