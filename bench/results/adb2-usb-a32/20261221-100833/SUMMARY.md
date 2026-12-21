# 20261221-100833

```
date: 2026-12-21T03:08:34Z
bin: target/release/adb2 label: adb2-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a32
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: audit-a32-20261221-100552
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: f7792de56e67f13741d797272281a1297b3b6b3191599d499062d3e91613a034
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3631262.73s
host: Apple M2 Pro, loadavg { 4.30 3.92 3.82 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 66.4 | 3.7 | 66.6 | 59.4 | 70.7 | 10 |
| d_exec_out_true | 22.9 | 3.8 | 22.5 | 17.9 | 37.3 | 30 |
| d_getprop | 36.0 | 3.7 | 36.1 | 30.7 | 42.9 | 30 |
| d_pm_list | 75.0 | 7.0 | 73.3 | 66.9 | 90.6 | 10 |
| d_pull_100m | 3962.6 | 183.0 | 4065.0 | 3760.4 | 4121.5 | 5 |
| d_push_1000x4k | 777.1 | 47.8 | 757.8 | 749.8 | 862.4 | 5 |
| d_push_100m | 4674.8 | 19.8 | 4662.7 | 4658.3 | 4699.9 | 5 |
| d_screencap | 675.5 | 5.3 | 675.4 | 662.4 | 680.7 | 10 |
| d_shell_batch50 | 731.8 | 14.9 | 735.0 | 704.9 | 757.2 | 10 |
| d_shell_true | 21.4 | 3.4 | 20.0 | 17.7 | 32.4 | 30 |
| d_shell_x50 | 1881.2 | 40.6 | 1886.2 | 1824.6 | 1935.2 | 5 |
| d_uidump | 2508.1 | 24.6 | 2501.8 | 2486.7 | 2547.4 | 5 |
| h_devices | 2.7 | 0.3 | 2.6 | 2.3 | 3.5 | 30 |
| h_version | 17.6 | 1.5 | 17.2 | 15.9 | 22.4 | 30 |
