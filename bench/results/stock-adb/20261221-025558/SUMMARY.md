# 20261221-025558

```
date: 2026-12-20T19:55:59Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: signoff-emu-20261221-025131
boot_id: f516c4fa-2987-4834-ac55-9bbd39089637
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 802.86s
host: Apple M2 Pro, loadavg { 4.99 6.50 7.40 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 27.9 | 1.4 | 27.9 | 25.9 | 30.5 | 10 |
| d_exec_out_true | 19.6 | 1.4 | 19.3 | 17.9 | 25.0 | 30 |
| d_getprop | 22.4 | 1.1 | 22.4 | 20.4 | 25.9 | 30 |
| d_pm_list | 30.2 | 2.7 | 29.1 | 28.4 | 37.4 | 10 |
| d_pull_100m | 670.8 | 110.2 | 664.6 | 519.6 | 799.5 | 5 |
| d_push_1000x4k | 230.4 | 20.1 | 219.6 | 216.2 | 264.3 | 5 |
| d_push_100m | 312.0 | 133.9 | 260.3 | 188.2 | 530.7 | 5 |
| d_screencap | 640.7 | 10.2 | 640.9 | 621.9 | 653.8 | 10 |
| d_shell_batch50 | 328.8 | 229.0 | 192.0 | 150.0 | 719.2 | 10 |
| d_shell_true | 21.0 | 1.3 | 20.8 | 18.6 | 24.1 | 30 |
| d_shell_x50 | 1161.5 | 30.7 | 1166.1 | 1126.7 | 1206.2 | 5 |
| d_uidump | 2093.9 | 11.2 | 2094.9 | 2079.4 | 2109.4 | 5 |
| h_devices | 15.2 | 3.6 | 14.7 | 13.3 | 33.8 | 30 |
| h_version | 14.2 | 0.8 | 14.1 | 12.7 | 16.5 | 30 |
