# 20261220-200218

```
date: 2026-12-20T13:02:19Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/pa22/target/release/adb2 label: adb2-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 99dba619167cd67af18698ee9bb15bc908655a9010f63e65c7a5ecd14a9ccac0
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 279828.90s
host: Apple M2 Pro, loadavg { 3.44 4.98 7.11 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 94.5 | 5.3 | 94.5 | 86.5 | 103.3 | 10 |
| d_exec_out_true | 54.4 | 4.3 | 54.8 | 45.5 | 61.9 | 30 |
| d_getprop | 48.4 | 5.4 | 47.6 | 38.1 | 59.0 | 30 |
| d_pm_list | 97.9 | 7.0 | 99.6 | 84.3 | 107.0 | 10 |
| d_pull_100m | 2583.3 | 161.7 | 2477.7 | 2449.0 | 2785.9 | 5 |
| d_push_1000x4k | 519.4 | 6.9 | 521.2 | 508.5 | 527.3 | 5 |
| d_push_100m | 2962.6 | 24.0 | 2970.1 | 2932.3 | 2993.5 | 5 |
| d_screencap | 579.9 | 13.2 | 579.0 | 560.2 | 603.1 | 10 |
| d_shell_batch50 | 1271.6 | 39.7 | 1273.2 | 1207.6 | 1326.4 | 10 |
| d_shell_true | 38.3 | 3.9 | 38.1 | 30.2 | 47.1 | 30 |
| d_shell_x50 | 2510.7 | 114.0 | 2541.9 | 2316.5 | 2607.2 | 5 |
| d_uidump | 2248.7 | 21.6 | 2244.1 | 2230.7 | 2286.0 | 5 |
| h_devices | 15.6 | 0.4 | 15.6 | 14.7 | 16.3 | 30 |
| h_version | 14.9 | 0.4 | 14.9 | 13.8 | 15.9 | 30 |
