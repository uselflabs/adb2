# 20261220-203851

```
date: 2026-12-20T13:38:52Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/pa22/target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5582
transport: emulator TCP
session: pa22-emu2-20261220
boot_id: 801e9c55-b421-40e1-a27f-499a05afe5d4
bin-sha256: 99dba619167cd67af18698ee9bb15bc908655a9010f63e65c7a5ecd14a9ccac0
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 2995.51s
host: Apple M2 Pro, loadavg { 3.94 13.24 18.51 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 16.3 | 2.4 | 15.8 | 13.9 | 21.0 | 10 |
| d_exec_out_true | 20.0 | 0.7 | 20.0 | 18.3 | 21.8 | 30 |
| d_getprop | 12.0 | 5.6 | 9.6 | 7.6 | 26.9 | 30 |
| d_pm_list | 12.6 | 0.4 | 12.6 | 12.0 | 13.6 | 10 |
| d_pull_100m | 438.5 | 35.7 | 460.3 | 382.0 | 465.9 | 5 |
| d_push_1000x4k | 211.4 | 16.1 | 203.9 | 202.7 | 240.1 | 5 |
| d_push_100m | 205.5 | 6.8 | 203.2 | 198.1 | 212.7 | 5 |
| d_screencap | 572.6 | 3.6 | 571.7 | 568.8 | 580.0 | 10 |
| d_shell_batch50 | 127.4 | 13.0 | 122.3 | 116.7 | 158.9 | 10 |
| d_shell_true | 6.7 | 0.7 | 6.6 | 5.5 | 9.4 | 30 |
| d_shell_x50 | 439.4 | 3.8 | 438.1 | 434.6 | 443.5 | 5 |
| d_uidump | 2181.3 | 40.5 | 2205.6 | 2136.9 | 2213.4 | 5 |
| h_devices | 14.9 | 0.5 | 14.9 | 14.1 | 16.0 | 30 |
| h_version | 14.6 | 0.6 | 14.6 | 13.5 | 15.9 | 30 |
