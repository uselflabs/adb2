# 20261221-032918

```
date: 2026-12-20T20:29:18Z
bin: target/release/adb2 label: adb2-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: signoff-a04-20261221-032651
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: ae740ae76362737d0cdddd954fb66e163be285df28f3f2d54dd48b6e562f362d
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2284497.61s
host: Apple M2 Pro, loadavg { 2.18 4.37 6.06 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 110.0 | 14.1 | 105.4 | 94.7 | 139.5 | 10 |
| d_exec_out_true | 31.7 | 1.6 | 31.8 | 28.4 | 34.6 | 30 |
| d_getprop | 48.9 | 2.2 | 49.1 | 44.7 | 57.3 | 30 |
| d_pm_list | 89.5 | 2.0 | 88.8 | 87.5 | 94.2 | 10 |
| d_pull_100m | 3999.7 | 264.7 | 3825.2 | 3793.5 | 4311.8 | 5 |
| d_push_1000x4k | 2524.4 | 4.4 | 2524.6 | 2517.6 | 2528.6 | 5 |
| d_push_100m | 3062.5 | 7.1 | 3064.0 | 3052.7 | 3071.6 | 5 |
| d_screencap | 825.3 | 7.6 | 826.8 | 812.9 | 835.0 | 10 |
| d_shell_batch50 | 1023.3 | 6.9 | 1020.1 | 1015.4 | 1034.6 | 10 |
| d_shell_true | 30.2 | 1.3 | 30.3 | 27.7 | 32.9 | 30 |
| d_shell_x50 | 2481.9 | 28.7 | 2476.8 | 2447.4 | 2513.5 | 5 |
| d_uidump | 3178.2 | 22.1 | 3174.2 | 3159.4 | 3215.2 | 5 |
| h_devices | 2.2 | 0.3 | 2.1 | 2.0 | 3.0 | 30 |
| h_version | 13.6 | 0.5 | 13.6 | 13.0 | 15.0 | 30 |
