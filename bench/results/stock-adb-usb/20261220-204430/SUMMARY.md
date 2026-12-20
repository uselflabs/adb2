# 20261220-204430

```
date: 2026-12-20T13:44:31Z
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
uptime: 282360.63s
host: Apple M2 Pro, loadavg { 3.77 7.33 13.95 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 89.9 | 13.7 | 90.0 | 73.3 | 113.1 | 10 |
| d_exec_out_true | 50.5 | 4.5 | 50.2 | 41.6 | 64.6 | 30 |
| d_getprop | 65.6 | 4.6 | 66.6 | 54.4 | 74.2 | 30 |
| d_pm_list | 113.0 | 5.1 | 112.3 | 105.8 | 120.1 | 10 |
| d_pull_100m | 2452.0 | 47.6 | 2457.2 | 2402.9 | 2511.4 | 5 |
| d_push_1000x4k | 371.4 | 6.4 | 373.1 | 362.4 | 379.1 | 5 |
| d_push_100m | 2919.7 | 22.2 | 2930.5 | 2881.5 | 2935.2 | 5 |
| d_screencap | 461.6 | 10.3 | 462.1 | 440.7 | 472.7 | 10 |
| d_shell_batch50 | 1374.7 | 34.6 | 1372.8 | 1295.6 | 1421.5 | 10 |
| d_shell_true | 52.5 | 2.8 | 52.7 | 47.0 | 58.1 | 30 |
| d_shell_x50 | 3333.2 | 61.3 | 3366.2 | 3245.6 | 3392.9 | 5 |
| d_uidump | 2203.1 | 18.9 | 2193.3 | 2186.3 | 2228.1 | 5 |
| h_devices | 13.3 | 0.4 | 13.3 | 12.4 | 14.1 | 30 |
| h_version | 12.7 | 0.4 | 12.6 | 12.0 | 13.8 | 30 |
