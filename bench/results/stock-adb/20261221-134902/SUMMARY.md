# 20261221-134902

```
date: 2026-12-21T06:49:05Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5570
transport: emulator TCP
session: rebase-20261221-134902-emulator-5570
boot_id: 3826c8b2-3590-4428-a683-364223f80b20
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 300.22s
host: Apple M2 Pro, loadavg { 3.23 4.56 5.65 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 27.2 | 2.0 | 27.4 | 24.2 | 30.8 | 10 |
| d_exec_out_true | 16.3 | 0.6 | 16.3 | 15.5 | 17.5 | 30 |
| d_getprop | 18.6 | 0.6 | 18.6 | 17.6 | 20.1 | 30 |
| d_pm_list | 27.3 | 3.0 | 26.3 | 24.9 | 35.0 | 10 |
| d_pull_100m | 467.9 | 64.1 | 451.8 | 407.8 | 536.8 | 5 |
| d_push_1000x4k | 284.8 | 74.3 | 259.6 | 208.2 | 367.6 | 5 |
| d_push_100m | 184.5 | 4.0 | 184.6 | 180.3 | 189.1 | 5 |
| d_screencap | 623.3 | 32.2 | 614.9 | 587.1 | 697.7 | 10 |
| d_shell_batch50 | 129.7 | 2.1 | 129.7 | 126.8 | 133.3 | 10 |
| d_shell_true | 16.8 | 0.5 | 16.8 | 15.7 | 17.8 | 30 |
| d_shell_x50 | 965.6 | 6.2 | 968.3 | 957.8 | 971.1 | 5 |
| d_uidump | 2082.5 | 28.2 | 2079.0 | 2043.1 | 2113.5 | 5 |
| h_devices | 12.6 | 0.6 | 12.4 | 11.8 | 13.7 | 30 |
| h_version | 12.3 | 0.4 | 12.4 | 11.7 | 13.0 | 30 |
