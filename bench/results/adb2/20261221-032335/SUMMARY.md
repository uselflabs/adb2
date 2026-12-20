# 20261221-032335

```
date: 2026-12-20T20:23:35Z
bin: target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: signoff-emu-20261221-031552
boot_id: f516c4fa-2987-4834-ac55-9bbd39089637
bin-sha256: ae740ae76362737d0cdddd954fb66e163be285df28f3f2d54dd48b6e562f362d
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 2459.53s
host: Apple M2 Pro, loadavg { 3.96 7.26 7.48 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 14.0 | 1.7 | 13.4 | 12.5 | 17.9 | 10 |
| d_exec_out_true | 6.3 | 0.8 | 6.1 | 5.3 | 8.1 | 30 |
| d_getprop | 9.5 | 1.5 | 9.4 | 7.7 | 15.4 | 30 |
| d_pm_list | 11.7 | 0.5 | 11.5 | 11.1 | 12.6 | 10 |
| d_pull_100m | 418.2 | 18.3 | 418.0 | 392.9 | 443.2 | 5 |
| d_push_1000x4k | 198.8 | 2.4 | 198.6 | 196.0 | 202.5 | 5 |
| d_push_100m | 184.9 | 9.1 | 182.7 | 177.0 | 200.4 | 5 |
| d_screencap | 543.5 | 5.7 | 541.1 | 538.6 | 555.2 | 10 |
| d_shell_batch50 | 118.1 | 2.9 | 118.8 | 112.4 | 122.3 | 10 |
| d_shell_true | 6.9 | 0.6 | 6.8 | 6.1 | 8.6 | 30 |
| d_shell_x50 | 450.6 | 16.5 | 449.8 | 428.4 | 472.2 | 5 |
| d_uidump | 2088.6 | 8.3 | 2086.6 | 2078.1 | 2098.8 | 5 |
| h_devices | 2.2 | 0.2 | 2.1 | 2.0 | 2.9 | 30 |
| h_version | 13.7 | 0.4 | 13.6 | 13.0 | 14.5 | 30 |
