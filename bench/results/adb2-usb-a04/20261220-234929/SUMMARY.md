# 20261220-234929

```
date: 2026-12-20T16:49:29Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/a04/main/target/release/adb2 label: adb2-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: a04-20261220-231949
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: 07de61cb21325bf45e72976f41dfd068798a8dbd95246b4303b2db3acd49f43c
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2271308.30s
host: Apple M2 Pro, loadavg { 2.61 3.46 4.46 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 98.5 | 10.8 | 95.7 | 87.4 | 122.8 | 10 |
| d_exec_out_true | 31.1 | 1.8 | 30.9 | 28.1 | 37.1 | 30 |
| d_getprop | 45.9 | 2.4 | 46.2 | 40.8 | 51.1 | 30 |
| d_pm_list | 81.5 | 5.5 | 82.0 | 73.8 | 90.2 | 10 |
| d_pull_100m | 3782.6 | 4.7 | 3782.3 | 3777.6 | 3789.2 | 5 |
| d_push_1000x4k | 2523.0 | 24.1 | 2532.5 | 2497.8 | 2553.1 | 5 |
| d_push_100m | 3037.6 | 24.9 | 3034.1 | 3010.4 | 3071.5 | 5 |
| d_screencap | 868.6 | 20.1 | 872.8 | 821.0 | 892.3 | 10 |
| d_shell_batch50 | 1012.1 | 10.8 | 1010.5 | 998.3 | 1027.1 | 10 |
| d_shell_true | 28.5 | 1.0 | 28.4 | 26.1 | 31.0 | 30 |
| d_shell_x50 | 2365.2 | 25.2 | 2357.6 | 2338.4 | 2392.8 | 5 |
| d_uidump | 2984.0 | 46.0 | 2996.7 | 2903.8 | 3020.6 | 5 |
| h_devices | 2.0 | 0.1 | 2.0 | 1.9 | 2.4 | 30 |
| h_version | 13.7 | 0.5 | 13.7 | 13.0 | 14.8 | 30 |
