# 20261221-134946

```
date: 2026-12-21T06:49:47Z
bin: target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5570
transport: emulator TCP
session: rebase-20261221-134902-emulator-5570
boot_id: 3826c8b2-3590-4428-a683-364223f80b20
bin-sha256: d5fc199bc9d55fb107b12971c80dd8dc44ca8366b357ac3c55d890a06d2b3c29
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 342.34s
host: Apple M2 Pro, loadavg { 3.64 4.48 5.57 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 16.5 | 1.7 | 15.9 | 14.9 | 20.3 | 10 |
| d_exec_out_true | 6.0 | 0.4 | 6.0 | 5.4 | 7.0 | 30 |
| d_getprop | 8.1 | 0.5 | 8.0 | 7.4 | 9.6 | 30 |
| d_pm_list | 14.0 | 1.1 | 13.9 | 12.5 | 16.2 | 10 |
| d_pull_100m | 441.6 | 19.8 | 442.4 | 409.9 | 458.6 | 5 |
| d_push_1000x4k | 208.9 | 4.4 | 208.9 | 203.7 | 213.5 | 5 |
| d_push_100m | 196.0 | 4.5 | 194.3 | 192.3 | 202.6 | 5 |
| d_screencap | 574.1 | 24.5 | 566.4 | 556.3 | 640.1 | 10 |
| d_shell_batch50 | 121.7 | 1.4 | 122.0 | 118.9 | 123.3 | 10 |
| d_shell_true | 6.1 | 0.5 | 6.0 | 5.6 | 7.6 | 30 |
| d_shell_x50 | 450.8 | 9.7 | 445.7 | 440.6 | 461.8 | 5 |
| d_uidump | 2137.6 | 80.2 | 2085.3 | 2077.7 | 2251.5 | 5 |
| h_devices | 2.4 | 0.2 | 2.4 | 2.2 | 2.8 | 30 |
| h_version | 14.8 | 0.4 | 14.8 | 14.0 | 15.6 | 30 |
