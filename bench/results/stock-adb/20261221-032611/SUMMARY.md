# 20261221-032611

```
date: 2026-12-20T20:26:11Z
bin: adb label: stock-adb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: signoff-emu-20261221-031552
boot_id: f516c4fa-2987-4834-ac55-9bbd39089637
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 2615.43s
host: Apple M2 Pro, loadavg { 2.80 5.72 6.83 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 28.4 | 2.7 | 28.2 | 25.7 | 35.1 | 10 |
| d_exec_out_true | 15.8 | 0.4 | 15.8 | 15.2 | 17.0 | 30 |
| d_getprop | 18.0 | 0.8 | 18.0 | 16.8 | 20.2 | 30 |
| d_pm_list | 25.7 | 1.1 | 26.0 | 24.0 | 27.0 | 10 |
| d_pull_100m | 434.3 | 15.8 | 445.7 | 416.5 | 446.0 | 5 |
| d_push_1000x4k | 198.1 | 1.7 | 198.9 | 195.8 | 199.5 | 5 |
| d_push_100m | 211.5 | 60.9 | 181.3 | 172.3 | 317.6 | 5 |
| d_screencap | 622.9 | 25.5 | 627.7 | 576.9 | 653.8 | 10 |
| d_shell_batch50 | 127.8 | 0.9 | 127.9 | 126.4 | 129.3 | 10 |
| d_shell_true | 16.2 | 0.5 | 16.1 | 15.5 | 18.0 | 30 |
| d_shell_x50 | 940.4 | 6.3 | 939.7 | 933.0 | 950.3 | 5 |
| d_uidump | 2092.8 | 55.9 | 2066.6 | 2041.7 | 2174.3 | 5 |
| h_devices | 12.1 | 0.3 | 12.1 | 11.7 | 12.8 | 30 |
| h_version | 11.8 | 0.4 | 11.7 | 11.3 | 12.6 | 30 |
