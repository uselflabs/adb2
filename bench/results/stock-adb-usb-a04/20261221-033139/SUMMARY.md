# 20261221-033139

```
date: 2026-12-20T20:31:40Z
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
uptime: 2284639.19s
host: Apple M2 Pro, loadavg { 3.64 3.94 5.61 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 124.3 | 15.0 | 119.2 | 108.8 | 159.9 | 10 |
| d_exec_out_true | 42.8 | 1.4 | 42.5 | 40.9 | 46.6 | 30 |
| d_getprop | 60.6 | 2.3 | 60.6 | 54.9 | 64.4 | 30 |
| d_pm_list | 101.9 | 3.1 | 102.2 | 95.3 | 106.3 | 10 |
| d_pull_100m | 3974.0 | 254.4 | 3798.7 | 3780.4 | 4254.0 | 5 |
| d_push_1000x4k | 2551.7 | 58.6 | 2530.5 | 2514.8 | 2655.8 | 5 |
| d_push_100m | 3068.9 | 6.8 | 3072.4 | 3057.8 | 3073.7 | 5 |
| d_screencap | 829.7 | 6.3 | 827.1 | 823.8 | 842.1 | 10 |
| d_shell_batch50 | 1044.8 | 5.1 | 1043.8 | 1037.7 | 1055.7 | 10 |
| d_shell_true | 42.3 | 1.5 | 42.2 | 40.1 | 46.0 | 30 |
| d_shell_x50 | 3073.4 | 16.0 | 3070.0 | 3052.7 | 3093.6 | 5 |
| d_uidump | 3142.8 | 40.5 | 3165.2 | 3072.8 | 3167.2 | 5 |
| h_devices | 12.4 | 0.5 | 12.4 | 11.5 | 13.4 | 30 |
| h_version | 12.1 | 0.6 | 12.0 | 11.2 | 13.6 | 30 |
