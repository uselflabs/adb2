# 20261220-205853

```
date: 2026-12-20T13:58:53Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5582
transport: emulator TCP
session: pa22-emu3-20261220
boot_id: 801e9c55-b421-40e1-a27f-499a05afe5d4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 4196.84s
host: Apple M2 Pro, loadavg { 3.15 3.78 7.58 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 30.3 | 4.0 | 29.6 | 25.1 | 36.9 | 10 |
| d_exec_out_true | 17.7 | 0.8 | 17.7 | 16.4 | 19.7 | 30 |
| d_getprop | 22.0 | 1.7 | 21.8 | 18.7 | 26.7 | 30 |
| d_pm_list | 25.1 | 0.8 | 25.3 | 23.5 | 26.1 | 10 |
| d_pull_100m | 429.9 | 30.3 | 430.9 | 400.5 | 477.2 | 5 |
| d_push_1000x4k | 255.4 | 60.0 | 274.2 | 190.8 | 325.8 | 5 |
| d_push_100m | 206.5 | 6.5 | 203.5 | 200.5 | 213.6 | 5 |
| d_screencap | 581.5 | 7.5 | 580.0 | 573.3 | 592.2 | 10 |
| d_shell_batch50 | 141.8 | 24.0 | 133.5 | 130.1 | 208.8 | 10 |
| d_shell_true | 22.2 | 7.6 | 20.7 | 19.2 | 62.1 | 30 |
| d_shell_x50 | 1167.9 | 114.2 | 1103.3 | 1068.9 | 1318.1 | 5 |
| d_uidump | 2050.1 | 13.5 | 2042.7 | 2038.1 | 2067.2 | 5 |
| h_devices | 14.1 | 0.6 | 14.0 | 13.1 | 16.5 | 30 |
| h_version | 13.1 | 0.4 | 13.1 | 12.5 | 14.0 | 30 |
