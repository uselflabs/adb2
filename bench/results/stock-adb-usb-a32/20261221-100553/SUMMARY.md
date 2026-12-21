# 20261221-100553

```
date: 2026-12-21T03:05:53Z
bin: adb label: stock-adb-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-100552
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3631102.24s
host: Apple M2 Pro, loadavg { 1.75 2.89 3.45 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 73.1 | 7.5 | 70.9 | 66.6 | 92.9 | 10 |
| d_exec_out_true | 35.3 | 2.7 | 35.3 | 30.4 | 40.0 | 30 |
| d_getprop | 46.5 | 3.1 | 45.9 | 40.7 | 53.9 | 30 |
| d_pm_list | 83.7 | 5.9 | 84.0 | 73.8 | 91.4 | 10 |
| d_pull_100m | 3810.4 | 128.9 | 3752.2 | 3749.6 | 4040.8 | 5 |
| d_push_1000x4k | 741.6 | 58.0 | 720.9 | 684.9 | 813.7 | 5 |
| d_push_100m | 4694.2 | 79.8 | 4674.6 | 4630.1 | 4830.5 | 5 |
| d_screencap | 690.5 | 14.1 | 689.6 | 672.2 | 712.1 | 10 |
| d_shell_batch50 | 746.7 | 14.3 | 749.9 | 724.2 | 765.0 | 10 |
| d_shell_true | 33.7 | 3.0 | 32.5 | 30.0 | 42.1 | 30 |
| d_shell_x50 | 2355.6 | 57.8 | 2348.6 | 2294.2 | 2432.7 | 5 |
| d_uidump | 2519.6 | 34.9 | 2524.3 | 2471.9 | 2557.7 | 5 |
| h_devices | 12.4 | 0.5 | 12.3 | 11.7 | 13.8 | 30 |
| h_version | 12.3 | 0.6 | 12.2 | 11.5 | 14.4 | 30 |
