# 20261220-200725

```
date: 2026-12-20T13:07:25Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5582
transport: emulator TCP
session: pa22-emu-20261220
boot_id: 801e9c55-b421-40e1-a27f-499a05afe5d4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1108.81s
host: Apple M2 Pro, loadavg { 3.59 4.74 6.36 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 29.1 | 3.0 | 28.1 | 25.9 | 33.4 | 10 |
| d_exec_out_true | 20.2 | 1.8 | 19.8 | 17.3 | 23.2 | 30 |
| d_getprop | 24.4 | 3.1 | 23.6 | 20.5 | 33.5 | 30 |
| d_pm_list | 28.7 | 2.7 | 28.0 | 26.1 | 35.6 | 10 |
| d_pull_100m | 542.1 | 254.0 | 479.5 | 346.6 | 967.3 | 5 |
| d_push_1000x4k | 243.7 | 58.4 | 204.9 | 198.4 | 318.3 | 5 |
| d_push_100m | 218.2 | 18.0 | 221.6 | 193.2 | 236.7 | 5 |
| d_screencap | 639.6 | 84.7 | 596.2 | 572.8 | 816.6 | 10 |
| d_shell_batch50 | 133.2 | 2.6 | 132.9 | 129.0 | 139.1 | 10 |
| d_shell_true | 21.0 | 2.2 | 20.4 | 18.7 | 29.1 | 30 |
| d_shell_x50 | 1059.3 | 22.6 | 1044.7 | 1040.9 | 1087.8 | 5 |
| d_uidump | 2125.7 | 27.6 | 2130.8 | 2086.0 | 2155.5 | 5 |
| h_devices | 13.4 | 0.3 | 13.4 | 12.7 | 14.1 | 30 |
| h_version | 13.2 | 1.0 | 13.0 | 12.1 | 16.9 | 30 |
