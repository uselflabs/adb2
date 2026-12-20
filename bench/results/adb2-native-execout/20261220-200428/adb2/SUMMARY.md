# 20261220-200515

```
date: 2026-12-20T13:05:15Z
bin: target/release/adb2 label: t5tmp-adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: t5-1797771868
boot_id: 9b521c49-51d0-4757-a536-626a4c7399bc
bin-sha256: 42fe36ad91e3585885ae8cb40498c111d86e8b3c58084a5282b9cd7aa3115d54
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1296.41s
host: Apple M2 Pro, loadavg { 5.53 4.98 6.67 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 16.3 | 2.0 | 15.5 | 14.5 | 20.4 | 10 |
| d_exec_out_true | 6.5 | 0.7 | 6.4 | 5.6 | 9.2 | 30 |
| d_getprop | 9.1 | 2.2 | 8.5 | 7.2 | 19.2 | 30 |
| d_pm_list | 14.5 | 1.1 | 14.4 | 13.0 | 16.6 | 10 |
| d_pull_100m | 660.7 | 254.1 | 558.5 | 405.3 | 1015.3 | 5 |
| d_push_1000x4k | 224.0 | 21.1 | 215.8 | 206.6 | 259.1 | 5 |
| d_push_100m | 396.2 | 196.8 | 439.3 | 199.8 | 664.2 | 5 |
| d_screencap | 594.7 | 18.1 | 593.2 | 573.4 | 635.6 | 10 |
| d_shell_batch50 | 149.1 | 20.0 | 141.6 | 129.2 | 176.8 | 10 |
| d_shell_true | 6.8 | 0.9 | 6.7 | 5.5 | 8.8 | 30 |
| d_shell_x50 | 451.0 | 16.6 | 453.4 | 424.3 | 469.2 | 5 |
| d_uidump | 2125.2 | 54.9 | 2086.4 | 2084.6 | 2193.2 | 5 |
| h_devices | 2.8 | 1.6 | 2.3 | 2.0 | 9.4 | 30 |
| h_version | 15.8 | 0.6 | 15.7 | 14.4 | 17.0 | 30 |
