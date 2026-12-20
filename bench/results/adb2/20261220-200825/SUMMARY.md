# 20261220-200825

```
date: 2026-12-20T13:08:25Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/pa22/target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5582
transport: emulator TCP
session: pa22-emu-20261220
boot_id: 801e9c55-b421-40e1-a27f-499a05afe5d4
bin-sha256: 99dba619167cd67af18698ee9bb15bc908655a9010f63e65c7a5ecd14a9ccac0
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 1168.60s
host: Apple M2 Pro, loadavg { 4.15 4.67 6.22 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 15.3 | 1.8 | 14.7 | 13.7 | 19.6 | 10 |
| d_exec_out_true | 21.0 | 1.2 | 20.6 | 18.7 | 23.4 | 30 |
| d_getprop | 8.1 | 0.7 | 7.9 | 7.1 | 9.3 | 30 |
| d_pm_list | 13.3 | 0.6 | 13.2 | 12.6 | 14.2 | 10 |
| d_pull_100m | 439.7 | 47.3 | 437.5 | 389.6 | 510.4 | 5 |
| d_push_1000x4k | 203.0 | 2.6 | 202.5 | 199.8 | 206.6 | 5 |
| d_push_100m | 206.5 | 7.5 | 204.0 | 198.1 | 215.9 | 5 |
| d_screencap | 592.2 | 9.1 | 590.7 | 583.5 | 609.6 | 10 |
| d_shell_batch50 | 125.1 | 2.6 | 125.0 | 121.7 | 128.7 | 10 |
| d_shell_true | 7.0 | 0.5 | 7.2 | 5.8 | 7.7 | 30 |
| d_shell_x50 | 453.3 | 18.2 | 442.7 | 439.6 | 481.6 | 5 |
| d_uidump | 2102.3 | 13.8 | 2096.5 | 2091.7 | 2124.7 | 5 |
| h_devices | 15.9 | 0.5 | 15.8 | 15.1 | 17.2 | 30 |
| h_version | 15.5 | 0.8 | 15.4 | 14.5 | 18.2 | 30 |
