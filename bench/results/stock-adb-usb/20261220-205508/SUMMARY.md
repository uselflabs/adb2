# 20261220-205508

```
date: 2026-12-20T13:55:08Z
bin: adb label: stock-adb-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb2-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 282998.38s
host: Apple M2 Pro, loadavg { 3.83 4.84 9.04 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 87.9 | 13.4 | 89.3 | 68.1 | 105.8 | 10 |
| d_exec_out_true | 55.3 | 3.9 | 55.6 | 46.5 | 61.2 | 30 |
| d_getprop | 67.8 | 5.5 | 67.7 | 58.7 | 78.0 | 30 |
| d_pm_list | 98.7 | 8.3 | 96.3 | 90.8 | 118.3 | 10 |
| d_pull_100m | 2501.2 | 117.9 | 2450.1 | 2442.2 | 2711.8 | 5 |
| d_push_1000x4k | 376.5 | 3.4 | 376.9 | 370.9 | 379.6 | 5 |
| d_push_100m | 2844.9 | 16.6 | 2849.0 | 2816.8 | 2858.0 | 5 |
| d_screencap | 1429.3 | 12.9 | 1434.9 | 1397.6 | 1440.5 | 10 |
| d_shell_batch50 | 1367.7 | 55.8 | 1379.9 | 1229.6 | 1440.8 | 10 |
| d_shell_true | 56.2 | 4.0 | 56.3 | 42.5 | 62.8 | 30 |
| d_shell_x50 | 3183.8 | 77.5 | 3220.1 | 3083.7 | 3263.0 | 5 |
| d_uidump | 2288.1 | 58.2 | 2316.0 | 2186.9 | 2324.9 | 5 |
| h_devices | 12.8 | 0.5 | 12.8 | 11.9 | 13.9 | 30 |
| h_version | 12.4 | 0.5 | 12.4 | 11.5 | 13.9 | 30 |
