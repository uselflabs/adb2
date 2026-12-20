# 20261220-210416

```
date: 2026-12-20T14:04:17Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/pa22/target/release/adb2 label: adb2-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb3-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 99dba619167cd67af18698ee9bb15bc908655a9010f63e65c7a5ecd14a9ccac0
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 283546.64s
host: Apple M2 Pro, loadavg { 3.31 3.78 6.40 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 95.5 | 5.2 | 95.6 | 86.9 | 101.7 | 10 |
| d_exec_out_true | 54.9 | 2.8 | 54.6 | 47.9 | 60.0 | 30 |
| d_getprop | 51.3 | 5.3 | 50.5 | 41.4 | 64.8 | 30 |
| d_pm_list | 86.9 | 6.8 | 86.4 | 78.4 | 99.3 | 10 |
| d_pull_100m | 2513.0 | 107.4 | 2471.8 | 2456.0 | 2704.7 | 5 |
| d_push_1000x4k | 380.0 | 8.2 | 380.2 | 367.8 | 390.2 | 5 |
| d_push_100m | 2895.2 | 19.3 | 2894.2 | 2876.0 | 2921.6 | 5 |
| d_screencap | 1455.7 | 25.1 | 1452.6 | 1424.8 | 1499.1 | 10 |
| d_shell_batch50 | 1365.1 | 35.4 | 1379.4 | 1311.4 | 1403.3 | 10 |
| d_shell_true | 38.2 | 3.9 | 38.2 | 28.7 | 44.0 | 30 |
| d_shell_x50 | 2728.9 | 20.5 | 2732.0 | 2701.9 | 2754.0 | 5 |
| d_uidump | 2323.8 | 55.6 | 2344.4 | 2238.4 | 2371.5 | 5 |
| h_devices | 14.4 | 0.5 | 14.3 | 13.8 | 16.0 | 30 |
| h_version | 14.7 | 2.5 | 14.0 | 13.5 | 27.6 | 30 |
