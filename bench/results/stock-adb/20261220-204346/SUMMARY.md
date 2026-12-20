# 20261220-204346

```
date: 2026-12-20T13:43:46Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5582
transport: emulator TCP
session: pa22-emu2-20261220
boot_id: 801e9c55-b421-40e1-a27f-499a05afe5d4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 3289.92s
host: Apple M2 Pro, loadavg { 3.67 7.87 14.49 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 29.9 | 3.5 | 31.6 | 24.5 | 34.4 | 10 |
| d_exec_out_true | 19.7 | 1.5 | 19.5 | 17.3 | 25.3 | 30 |
| d_getprop | 27.4 | 6.3 | 24.7 | 19.5 | 44.1 | 30 |
| d_pm_list | 27.3 | 0.7 | 27.2 | 26.6 | 29.1 | 10 |
| d_pull_100m | 403.0 | 22.6 | 391.7 | 383.6 | 439.9 | 5 |
| d_push_1000x4k | 236.2 | 47.9 | 219.7 | 200.1 | 315.1 | 5 |
| d_push_100m | 233.7 | 29.9 | 218.0 | 208.7 | 274.1 | 5 |
| d_screencap | 588.0 | 15.4 | 581.6 | 576.8 | 621.7 | 10 |
| d_shell_batch50 | 146.9 | 7.0 | 145.6 | 138.1 | 157.7 | 10 |
| d_shell_true | 20.5 | 1.4 | 20.2 | 18.4 | 23.5 | 30 |
| d_shell_x50 | 1136.5 | 61.0 | 1122.1 | 1071.7 | 1209.1 | 5 |
| d_uidump | 2143.9 | 14.0 | 2143.1 | 2128.6 | 2162.1 | 5 |
| h_devices | 13.4 | 0.6 | 13.3 | 12.5 | 14.5 | 30 |
| h_version | 12.8 | 0.5 | 12.8 | 11.9 | 13.6 | 30 |
