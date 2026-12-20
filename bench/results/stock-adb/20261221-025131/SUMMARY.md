# 20261221-025131

```
date: 2026-12-20T19:51:35Z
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
uptime: 538.94s
host: Apple M2 Pro, loadavg { 3.50 8.17 8.15 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 30.8 | 2.8 | 30.4 | 27.4 | 36.6 | 10 |
| d_exec_out_true | 19.5 | 1.3 | 19.5 | 17.4 | 22.8 | 30 |
| d_getprop | 23.3 | 2.7 | 22.5 | 20.2 | 32.1 | 30 |
| d_pm_list | 28.9 | 3.6 | 27.6 | 25.0 | 35.8 | 10 |
| d_pull_100m | 484.7 | 7.2 | 485.1 | 476.5 | 494.0 | 5 |
| d_push_1000x4k | 238.7 | 39.1 | 223.1 | 215.4 | 308.3 | 5 |
| d_push_100m | 204.8 | 10.6 | 201.0 | 192.1 | 216.6 | 5 |
| d_screencap | 636.7 | 18.6 | 632.7 | 599.7 | 673.0 | 10 |
| d_shell_batch50 | 149.4 | 5.1 | 151.0 | 138.8 | 157.5 | 10 |
| d_shell_true | 22.7 | 2.5 | 22.0 | 18.7 | 27.5 | 30 |
| d_shell_x50 | 1115.4 | 48.9 | 1118.3 | 1043.4 | 1177.0 | 5 |
| d_uidump | 2093.5 | 16.8 | 2083.4 | 2078.9 | 2117.5 | 5 |
| h_devices | 14.6 | 0.9 | 14.7 | 13.1 | 16.8 | 30 |
| h_version | 15.9 | 4.5 | 14.9 | 12.6 | 35.5 | 30 |
