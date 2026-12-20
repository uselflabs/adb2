# 20261220-200425

```
date: 2026-12-20T13:04:26Z
bin: adb label: stock-adb-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 279955.58s
host: Apple M2 Pro, loadavg { 3.79 4.56 6.63 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 85.5 | 9.1 | 82.8 | 74.0 | 101.5 | 10 |
| d_exec_out_true | 48.6 | 5.5 | 47.5 | 44.0 | 76.6 | 30 |
| d_getprop | 60.6 | 3.9 | 60.6 | 52.2 | 66.2 | 30 |
| d_pm_list | 104.7 | 5.9 | 103.2 | 98.3 | 116.3 | 10 |
| d_pull_100m | 2532.3 | 129.4 | 2486.1 | 2414.0 | 2750.1 | 5 |
| d_push_1000x4k | 515.2 | 9.0 | 518.3 | 502.3 | 525.0 | 5 |
| d_push_100m | 2731.1 | 15.5 | 2736.0 | 2712.0 | 2745.4 | 5 |
| d_screencap | 552.5 | 12.4 | 554.6 | 523.6 | 569.2 | 10 |
| d_shell_batch50 | 1359.5 | 69.7 | 1368.2 | 1192.4 | 1429.6 | 10 |
| d_shell_true | 53.9 | 3.2 | 54.1 | 48.2 | 59.9 | 30 |
| d_shell_x50 | 2873.6 | 346.5 | 2791.6 | 2511.5 | 3266.4 | 5 |
| d_uidump | 2283.3 | 26.6 | 2295.3 | 2239.7 | 2303.2 | 5 |
| h_devices | 13.6 | 0.5 | 13.5 | 13.0 | 14.8 | 30 |
| h_version | 13.1 | 0.6 | 13.2 | 12.1 | 14.5 | 30 |
