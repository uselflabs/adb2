# 20261220-235754

```
date: 2026-12-20T16:57:55Z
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
uptime: 2271814.27s
host: Apple M2 Pro, loadavg { 3.96 4.77 4.76 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 120.9 | 11.8 | 117.3 | 103.5 | 143.5 | 10 |
| d_exec_out_true | 43.3 | 3.3 | 42.6 | 36.9 | 51.9 | 30 |
| d_getprop | 60.2 | 5.2 | 59.0 | 52.5 | 74.7 | 30 |
| d_pm_list | 103.1 | 3.4 | 103.7 | 96.9 | 108.3 | 10 |
| d_pull_100m | 3997.7 | 256.4 | 3819.4 | 3801.8 | 4334.9 | 5 |
| d_push_1000x4k | 2520.2 | 8.2 | 2524.5 | 2511.3 | 2529.2 | 5 |
| d_push_100m | 3060.9 | 25.7 | 3057.2 | 3032.8 | 3099.2 | 5 |
| d_screencap | 847.3 | 7.2 | 849.0 | 835.0 | 858.3 | 10 |
| d_shell_batch50 | 1045.1 | 7.2 | 1042.3 | 1038.3 | 1061.3 | 10 |
| d_shell_true | 43.7 | 4.1 | 42.4 | 39.2 | 57.1 | 30 |
| d_shell_x50 | 3065.0 | 87.9 | 3073.7 | 2936.6 | 3179.7 | 5 |
| d_uidump | 3176.1 | 57.8 | 3169.2 | 3117.2 | 3270.9 | 5 |
| h_devices | 18.5 | 5.2 | 17.2 | 13.4 | 37.1 | 30 |
| h_version | 12.9 | 1.2 | 12.7 | 11.6 | 18.0 | 30 |
