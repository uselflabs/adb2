# 20261220-210014

```
date: 2026-12-20T14:00:15Z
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
uptime: 4278.09s
host: Apple M2 Pro, loadavg { 3.86 3.82 7.25 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 26.2 | 0.7 | 26.3 | 24.7 | 27.5 | 10 |
| d_exec_out_true | 19.1 | 1.3 | 19.2 | 16.7 | 21.5 | 30 |
| d_getprop | 21.2 | 1.3 | 21.3 | 18.5 | 24.4 | 30 |
| d_pm_list | 26.3 | 1.3 | 26.2 | 24.8 | 28.6 | 10 |
| d_pull_100m | 406.2 | 13.3 | 406.7 | 394.7 | 427.2 | 5 |
| d_push_1000x4k | 232.2 | 57.5 | 207.8 | 200.5 | 334.9 | 5 |
| d_push_100m | 201.4 | 5.6 | 202.3 | 192.0 | 207.0 | 5 |
| d_screencap | 588.8 | 4.1 | 588.4 | 582.9 | 595.8 | 10 |
| d_shell_batch50 | 145.3 | 5.5 | 143.0 | 140.2 | 157.1 | 10 |
| d_shell_true | 20.2 | 1.5 | 19.8 | 18.7 | 26.2 | 30 |
| d_shell_x50 | 1080.6 | 59.2 | 1058.4 | 1038.7 | 1184.9 | 5 |
| d_uidump | 2066.9 | 21.1 | 2064.8 | 2044.5 | 2098.7 | 5 |
| h_devices | 14.1 | 0.8 | 14.0 | 12.8 | 15.8 | 30 |
| h_version | 13.2 | 0.6 | 13.2 | 12.3 | 15.5 | 30 |
