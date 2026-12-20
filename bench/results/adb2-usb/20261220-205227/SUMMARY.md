# 20261220-205227

```
date: 2026-12-20T13:52:28Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/pa22/target/release/adb2 label: adb2-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb2-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 99dba619167cd67af18698ee9bb15bc908655a9010f63e65c7a5ecd14a9ccac0
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 282837.56s
host: Apple M2 Pro, loadavg { 3.93 5.29 10.03 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 73.9 | 7.1 | 74.0 | 59.8 | 84.9 | 10 |
| d_exec_out_true | 48.2 | 4.8 | 48.9 | 36.7 | 56.9 | 30 |
| d_getprop | 36.1 | 8.5 | 38.7 | 16.5 | 48.9 | 30 |
| d_pm_list | 94.5 | 10.2 | 94.7 | 79.3 | 113.4 | 10 |
| d_pull_100m | 2592.6 | 114.8 | 2550.5 | 2477.9 | 2735.5 | 5 |
| d_push_1000x4k | 457.7 | 17.3 | 462.1 | 438.0 | 477.9 | 5 |
| d_push_100m | 2866.1 | 22.4 | 2871.8 | 2831.0 | 2890.8 | 5 |
| d_screencap | 1397.0 | 806.5 | 1776.1 | 437.9 | 2171.5 | 10 |
| d_shell_batch50 | 1163.1 | 63.9 | 1164.1 | 1051.9 | 1273.0 | 10 |
| d_shell_true | 33.3 | 6.2 | 33.4 | 22.4 | 43.4 | 30 |
| d_shell_x50 | 2136.7 | 123.6 | 2107.8 | 1991.6 | 2323.3 | 5 |
| d_uidump | 2386.0 | 34.0 | 2399.4 | 2347.8 | 2421.9 | 5 |
| h_devices | 15.4 | 1.9 | 14.9 | 13.7 | 24.2 | 30 |
| h_version | 14.5 | 0.9 | 14.3 | 13.5 | 17.8 | 30 |
