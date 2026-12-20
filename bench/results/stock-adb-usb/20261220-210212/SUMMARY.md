# 20261220-210212

```
date: 2026-12-20T14:02:12Z
bin: adb label: stock-adb-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb3-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 283422.32s
host: Apple M2 Pro, loadavg { 3.86 4.08 6.92 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 105.4 | 24.9 | 97.5 | 74.6 | 148.0 | 10 |
| d_exec_out_true | 50.8 | 3.5 | 50.5 | 44.3 | 58.2 | 30 |
| d_getprop | 64.4 | 5.0 | 65.6 | 56.1 | 73.0 | 30 |
| d_pm_list | 102.3 | 6.5 | 102.7 | 88.1 | 109.8 | 10 |
| d_pull_100m | 2445.7 | 109.5 | 2398.4 | 2390.6 | 2641.4 | 5 |
| d_push_1000x4k | 380.9 | 22.7 | 372.5 | 361.3 | 419.7 | 5 |
| d_push_100m | 2723.7 | 47.4 | 2744.6 | 2671.0 | 2764.6 | 5 |
| d_screencap | 1432.9 | 29.0 | 1421.6 | 1409.4 | 1489.9 | 10 |
| d_shell_batch50 | 1362.9 | 22.9 | 1375.1 | 1326.6 | 1386.3 | 10 |
| d_shell_true | 50.8 | 4.4 | 50.4 | 41.0 | 60.4 | 30 |
| d_shell_x50 | 3154.2 | 62.5 | 3147.8 | 3081.0 | 3249.1 | 5 |
| d_uidump | 2314.4 | 34.3 | 2333.6 | 2260.7 | 2340.4 | 5 |
| h_devices | 13.0 | 0.4 | 12.9 | 12.4 | 14.3 | 30 |
| h_version | 12.9 | 0.5 | 12.8 | 12.1 | 14.0 | 30 |
