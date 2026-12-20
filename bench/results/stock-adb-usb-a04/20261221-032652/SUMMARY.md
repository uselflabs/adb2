# 20261221-032652

```
date: 2026-12-20T20:26:52Z
bin: adb label: stock-adb-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: signoff-a04-20261221-032651
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2284351.55s
host: Apple M2 Pro, loadavg { 3.79 5.56 6.71 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 121.3 | 18.5 | 116.3 | 101.7 | 170.3 | 10 |
| d_exec_out_true | 39.1 | 1.0 | 39.2 | 36.8 | 42.0 | 30 |
| d_getprop | 55.6 | 1.6 | 55.6 | 52.3 | 60.4 | 30 |
| d_pm_list | 104.1 | 2.7 | 104.3 | 99.8 | 107.9 | 10 |
| d_pull_100m | 3856.4 | 189.3 | 3778.9 | 3748.7 | 4194.2 | 5 |
| d_push_1000x4k | 2526.6 | 4.8 | 2526.6 | 2521.4 | 2533.7 | 5 |
| d_push_100m | 3072.0 | 20.8 | 3066.9 | 3056.2 | 3107.5 | 5 |
| d_screencap | 852.4 | 9.1 | 849.6 | 841.6 | 875.6 | 10 |
| d_shell_batch50 | 1041.5 | 10.8 | 1046.7 | 1018.4 | 1050.6 | 10 |
| d_shell_true | 39.6 | 1.7 | 39.6 | 36.7 | 43.0 | 30 |
| d_shell_x50 | 2833.3 | 64.8 | 2816.1 | 2764.9 | 2932.0 | 5 |
| d_uidump | 3190.9 | 5.8 | 3188.1 | 3186.7 | 3200.9 | 5 |
| h_devices | 13.8 | 0.9 | 14.0 | 12.5 | 15.4 | 30 |
| h_version | 13.5 | 0.8 | 13.9 | 12.0 | 14.4 | 30 |
