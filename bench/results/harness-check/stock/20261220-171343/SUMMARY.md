# 20261220-171343

```
date: 2026-12-20T10:13:43Z
bin: adb label: harness-check/stock
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5580
transport: emulator TCP
android: 17
uptime: 93.95s
host: Apple M2 Pro, loadavg { 4.41 4.89 5.21 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 45.6 | 8.2 | 44.6 | 34.6 | 61.2 | 10 |
| d_exec_out_true | 19.3 | 1.3 | 18.9 | 17.8 | 23.7 | 30 |
| d_getprop | 24.2 | 1.9 | 23.8 | 21.4 | 30.9 | 30 |
| d_pm_list | 27.2 | 4.0 | 26.1 | 24.4 | 37.9 | 10 |
| d_pull_100m | 456.8 | 54.9 | 458.3 | 376.3 | 527.8 | 5 |
| d_push_1000x4k | 214.2 | 25.3 | 206.8 | 198.8 | 258.9 | 5 |
| d_push_100m | 227.6 | 70.2 | 183.3 | 180.0 | 341.3 | 5 |
| d_screencap | 594.0 | 31.0 | 587.0 | 565.8 | 669.7 | 10 |
| d_shell_batch50 | 173.0 | 14.6 | 173.9 | 146.4 | 194.4 | 10 |
| d_shell_true | 20.8 | 2.0 | 20.3 | 18.4 | 24.7 | 30 |
| d_shell_x50 | 1123.0 | 36.6 | 1118.1 | 1082.1 | 1181.2 | 5 |
| d_uidump | 2386.0 | 443.9 | 2197.7 | 2153.4 | 3178.9 | 5 |
| h_devices | 14.8 | 1.5 | 14.5 | 13.5 | 21.4 | 30 |
| h_version | 13.5 | 0.8 | 13.4 | 12.3 | 15.3 | 30 |
