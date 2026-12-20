# 20261220-210619

```
date: 2026-12-20T14:06:20Z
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
uptime: 283669.91s
host: Apple M2 Pro, loadavg { 2.16 3.12 5.79 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 97.9 | 13.1 | 95.6 | 80.9 | 123.4 | 10 |
| d_exec_out_true | 50.7 | 3.9 | 50.3 | 45.0 | 65.7 | 30 |
| d_getprop | 63.6 | 7.1 | 64.4 | 53.6 | 78.6 | 30 |
| d_pm_list | 75.4 | 7.2 | 73.6 | 65.4 | 85.5 | 10 |
| d_pull_100m | 2500.8 | 116.6 | 2452.8 | 2436.2 | 2709.0 | 5 |
| d_push_1000x4k | 412.2 | 2.3 | 411.9 | 409.7 | 414.8 | 5 |
| d_push_100m | 2877.8 | 40.4 | 2898.5 | 2824.4 | 2914.3 | 5 |
| d_screencap | 1646.1 | 85.6 | 1609.1 | 1569.1 | 1832.2 | 10 |
| d_shell_batch50 | 1316.3 | 173.0 | 1384.1 | 840.6 | 1415.3 | 10 |
| d_shell_true | 55.6 | 3.2 | 55.7 | 45.4 | 62.1 | 30 |
| d_shell_x50 | 2649.8 | 689.0 | 3088.9 | 1699.1 | 3219.4 | 5 |
| d_uidump | 2361.6 | 15.1 | 2365.8 | 2344.7 | 2378.7 | 5 |
| h_devices | 12.6 | 0.4 | 12.6 | 12.0 | 13.5 | 30 |
| h_version | 12.3 | 0.5 | 12.2 | 11.6 | 13.4 | 30 |
