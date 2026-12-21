# 20261221-135023

```
date: 2026-12-21T06:50:23Z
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
uptime: 378.94s
host: Apple M2 Pro, loadavg { 3.69 4.38 5.48 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 26.9 | 1.9 | 26.3 | 25.3 | 31.6 | 10 |
| d_exec_out_true | 18.1 | 1.1 | 17.8 | 16.8 | 22.2 | 30 |
| d_getprop | 21.3 | 0.8 | 21.4 | 19.1 | 22.7 | 30 |
| d_pm_list | 24.5 | 0.3 | 24.4 | 24.1 | 25.1 | 10 |
| d_pull_100m | 443.2 | 32.5 | 440.0 | 407.5 | 477.9 | 5 |
| d_push_1000x4k | 206.8 | 4.0 | 206.9 | 201.5 | 212.7 | 5 |
| d_push_100m | 247.6 | 108.7 | 198.3 | 195.6 | 442.0 | 5 |
| d_screencap | 605.9 | 34.7 | 597.8 | 568.7 | 680.7 | 10 |
| d_shell_batch50 | 138.5 | 4.3 | 137.2 | 134.0 | 147.4 | 10 |
| d_shell_true | 19.4 | 1.4 | 19.1 | 16.9 | 23.0 | 30 |
| d_shell_x50 | 1057.0 | 9.3 | 1055.0 | 1044.6 | 1066.8 | 5 |
| d_uidump | 2160.4 | 26.8 | 2154.5 | 2128.3 | 2201.8 | 5 |
| h_devices | 13.7 | 0.4 | 13.7 | 13.2 | 14.6 | 30 |
| h_version | 13.0 | 0.6 | 12.9 | 12.3 | 15.1 | 30 |
