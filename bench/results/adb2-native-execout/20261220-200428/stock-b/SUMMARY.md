# 20261220-200555

```
date: 2026-12-20T13:05:56Z
bin: adb label: t5tmp-stock-b
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: t5-1797771868
boot_id: 9b521c49-51d0-4757-a536-626a4c7399bc
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1336.80s
host: Apple M2 Pro, loadavg { 7.84 5.59 6.81 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 28.5 | 2.8 | 27.7 | 25.9 | 35.2 | 10 |
| d_exec_out_true | 18.9 | 2.4 | 18.5 | 16.4 | 30.7 | 30 |
| d_getprop | 21.6 | 2.2 | 20.8 | 18.5 | 29.4 | 30 |
| d_pm_list | 27.9 | 1.8 | 27.7 | 26.0 | 32.2 | 10 |
| d_pull_100m | 451.4 | 26.0 | 453.6 | 408.5 | 475.3 | 5 |
| d_push_1000x4k | 221.5 | 27.2 | 203.8 | 201.5 | 263.2 | 5 |
| d_push_100m | 198.3 | 5.3 | 195.9 | 194.7 | 207.4 | 5 |
| d_screencap | 595.3 | 7.4 | 594.4 | 584.7 | 609.2 | 10 |
| d_shell_batch50 | 140.3 | 4.9 | 140.8 | 130.0 | 147.1 | 10 |
| d_shell_true | 19.8 | 1.5 | 19.3 | 17.7 | 23.3 | 30 |
| d_shell_x50 | 1105.6 | 103.3 | 1062.7 | 1037.7 | 1288.3 | 5 |
| d_uidump | 2117.2 | 16.5 | 2120.3 | 2095.8 | 2134.7 | 5 |
| h_devices | 13.8 | 0.6 | 13.9 | 12.6 | 15.0 | 30 |
| h_version | 13.7 | 0.7 | 13.6 | 12.8 | 16.7 | 30 |
