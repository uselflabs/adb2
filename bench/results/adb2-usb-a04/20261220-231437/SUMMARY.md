# 20261220-231437

```
date: 2026-12-20T16:14:38Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/a04/main/target/release/adb2 label: adb2-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: a04-20261220-231209
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: 07de61cb21325bf45e72976f41dfd068798a8dbd95246b4303b2db3acd49f43c
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2269216.82s
host: Apple M2 Pro, loadavg { 3.96 4.53 5.00 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 89.9 | 4.9 | 88.3 | 83.3 | 99.0 | 10 |
| d_exec_out_true | 27.8 | 3.0 | 27.8 | 22.7 | 41.0 | 30 |
| d_getprop | 42.4 | 1.2 | 42.5 | 39.3 | 44.3 | 30 |
| d_pm_list | 78.8 | 2.9 | 78.7 | 75.6 | 82.4 | 10 |
| d_pull_100m | 3868.6 | 184.4 | 3799.5 | 3755.0 | 4195.8 | 5 |
| d_push_1000x4k | 2518.3 | 37.9 | 2527.1 | 2452.5 | 2545.8 | 5 |
| d_push_100m | 3085.3 | 36.1 | 3098.9 | 3033.9 | 3125.9 | 5 |
| d_screencap | 869.5 | 18.5 | 875.2 | 818.4 | 882.0 | 10 |
| d_shell_batch50 | 1003.2 | 10.4 | 1001.1 | 989.2 | 1026.3 | 10 |
| d_shell_true | 26.8 | 1.8 | 26.9 | 22.3 | 30.2 | 30 |
| d_shell_x50 | 2225.4 | 12.5 | 2227.6 | 2210.1 | 2237.6 | 5 |
| d_uidump | 2986.3 | 25.1 | 2996.0 | 2946.5 | 3009.6 | 5 |
| h_devices | 2.4 | 0.2 | 2.3 | 2.1 | 2.8 | 30 |
| h_version | 15.5 | 0.7 | 15.4 | 14.2 | 16.9 | 30 |
