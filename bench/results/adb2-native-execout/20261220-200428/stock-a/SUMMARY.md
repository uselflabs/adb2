# 20261220-200428

```
date: 2026-12-20T13:04:29Z
bin: adb label: t5tmp-stock-a
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: t5-1797771868
boot_id: 9b521c49-51d0-4757-a536-626a4c7399bc
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1250.33s
host: Apple M2 Pro, loadavg { 3.79 4.56 6.63 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 30.3 | 3.1 | 30.2 | 26.4 | 35.6 | 10 |
| d_exec_out_true | 18.9 | 3.4 | 18.2 | 17.0 | 35.7 | 30 |
| d_getprop | 20.1 | 1.0 | 19.9 | 18.4 | 22.9 | 30 |
| d_pm_list | 32.4 | 3.8 | 32.7 | 26.9 | 37.5 | 10 |
| d_pull_100m | 490.5 | 13.8 | 487.7 | 476.0 | 511.8 | 5 |
| d_push_1000x4k | 255.9 | 43.7 | 247.2 | 215.3 | 327.3 | 5 |
| d_push_100m | 307.0 | 100.5 | 266.2 | 210.8 | 464.5 | 5 |
| d_screencap | 666.4 | 57.3 | 650.6 | 613.8 | 796.4 | 10 |
| d_shell_batch50 | 137.8 | 2.4 | 137.3 | 134.7 | 142.2 | 10 |
| d_shell_true | 17.7 | 0.7 | 17.8 | 16.2 | 19.1 | 30 |
| d_shell_x50 | 1297.8 | 304.7 | 1139.0 | 1040.3 | 1688.0 | 5 |
| d_uidump | 2109.7 | 19.5 | 2101.8 | 2093.2 | 2142.0 | 5 |
| h_devices | 13.5 | 0.4 | 13.6 | 12.7 | 14.4 | 30 |
| h_version | 13.7 | 1.1 | 13.4 | 12.3 | 17.4 | 30 |
