# 20261220-203804

```
date: 2026-12-20T13:38:04Z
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
uptime: 2947.82s
host: Apple M2 Pro, loadavg { 3.95 14.97 19.40 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 35.5 | 5.8 | 33.2 | 30.2 | 48.3 | 10 |
| d_exec_out_true | 25.9 | 5.6 | 25.7 | 17.7 | 44.7 | 30 |
| d_getprop | 32.6 | 9.2 | 29.6 | 21.3 | 55.4 | 30 |
| d_pm_list | 25.8 | 0.8 | 25.6 | 24.7 | 27.1 | 10 |
| d_pull_100m | 461.2 | 14.5 | 460.9 | 444.1 | 479.0 | 5 |
| d_push_1000x4k | 196.3 | 2.6 | 196.6 | 192.9 | 199.1 | 5 |
| d_push_100m | 244.3 | 80.1 | 203.2 | 197.7 | 384.8 | 5 |
| d_screencap | 586.4 | 21.2 | 580.7 | 565.2 | 627.9 | 10 |
| d_shell_batch50 | 134.7 | 2.2 | 134.9 | 131.3 | 139.0 | 10 |
| d_shell_true | 33.0 | 9.1 | 30.5 | 21.2 | 59.6 | 30 |
| d_shell_x50 | 1165.9 | 130.5 | 1087.4 | 1061.5 | 1354.0 | 5 |
| d_uidump | 2147.8 | 9.0 | 2146.9 | 2136.2 | 2157.1 | 5 |
| h_devices | 13.7 | 0.7 | 13.7 | 12.7 | 15.2 | 30 |
| h_version | 12.9 | 0.7 | 12.8 | 11.7 | 14.9 | 30 |
