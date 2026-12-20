# 20261220-231700

```
date: 2026-12-20T16:17:01Z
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
uptime: 2269360.16s
host: Apple M2 Pro, loadavg { 3.21 3.80 4.62 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 105.8 | 6.3 | 106.4 | 96.6 | 117.3 | 10 |
| d_exec_out_true | 41.8 | 1.1 | 41.6 | 40.0 | 45.1 | 30 |
| d_getprop | 55.4 | 2.4 | 55.3 | 48.8 | 61.4 | 30 |
| d_pm_list | 105.1 | 4.3 | 104.9 | 98.6 | 110.6 | 10 |
| d_pull_100m | 4255.6 | 286.7 | 4340.1 | 3940.5 | 4568.3 | 5 |
| d_push_1000x4k | 2542.8 | 43.6 | 2530.5 | 2496.7 | 2614.5 | 5 |
| d_push_100m | 3046.5 | 30.2 | 3038.1 | 3017.8 | 3082.2 | 5 |
| d_screencap | 863.2 | 31.2 | 867.5 | 809.3 | 903.7 | 10 |
| d_shell_batch50 | 1027.1 | 10.7 | 1028.2 | 1003.3 | 1040.6 | 10 |
| d_shell_true | 39.9 | 1.5 | 39.5 | 37.9 | 45.4 | 30 |
| d_shell_x50 | 2768.4 | 35.5 | 2773.6 | 2722.4 | 2807.4 | 5 |
| d_uidump | 2973.0 | 33.2 | 2985.5 | 2921.2 | 3002.8 | 5 |
| h_devices | 14.9 | 1.1 | 15.2 | 13.0 | 18.3 | 30 |
| h_version | 17.7 | 8.9 | 13.6 | 12.5 | 42.2 | 30 |
