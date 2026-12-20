# 20261220-233232

```
date: 2026-12-20T16:32:32Z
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
uptime: 2270291.58s
host: Apple M2 Pro, loadavg { 3.97 5.24 5.50 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 102.8 | 4.3 | 103.7 | 97.3 | 108.5 | 10 |
| d_exec_out_true | 38.7 | 0.9 | 38.7 | 36.9 | 41.1 | 30 |
| d_getprop | 63.3 | 12.1 | 58.3 | 51.0 | 97.5 | 30 |
| d_pm_list | 106.0 | 6.4 | 104.4 | 100.9 | 123.2 | 10 |
| d_pull_100m | 3914.5 | 178.2 | 3795.9 | 3766.8 | 4120.8 | 5 |
| d_push_1000x4k | 2497.8 | 67.4 | 2516.4 | 2382.8 | 2559.7 | 5 |
| d_push_100m | 3105.8 | 35.9 | 3094.0 | 3082.5 | 3169.4 | 5 |
| d_screencap | 895.8 | 23.7 | 902.3 | 831.6 | 916.1 | 10 |
| d_shell_batch50 | 1032.2 | 18.5 | 1026.2 | 1011.2 | 1067.2 | 10 |
| d_shell_true | 41.0 | 1.2 | 40.9 | 38.4 | 43.2 | 30 |
| d_shell_x50 | 2977.9 | 51.8 | 2979.3 | 2897.5 | 3025.0 | 5 |
| d_uidump | 2979.9 | 58.0 | 2996.0 | 2903.3 | 3035.5 | 5 |
| h_devices | 12.5 | 0.5 | 12.5 | 11.8 | 13.9 | 30 |
| h_version | 12.0 | 0.5 | 11.9 | 11.3 | 13.5 | 30 |
