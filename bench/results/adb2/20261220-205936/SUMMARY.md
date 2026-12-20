# 20261220-205936

```
date: 2026-12-20T13:59:36Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/pa22/target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5582
transport: emulator TCP
session: pa22-emu3-20261220
boot_id: 801e9c55-b421-40e1-a27f-499a05afe5d4
bin-sha256: 99dba619167cd67af18698ee9bb15bc908655a9010f63e65c7a5ecd14a9ccac0
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 4239.92s
host: Apple M2 Pro, loadavg { 3.03 3.68 7.35 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 15.6 | 1.2 | 15.3 | 14.2 | 17.7 | 10 |
| d_exec_out_true | 21.4 | 1.6 | 21.0 | 19.2 | 27.6 | 30 |
| d_getprop | 10.3 | 1.2 | 10.3 | 7.9 | 12.6 | 30 |
| d_pm_list | 13.2 | 0.3 | 13.1 | 12.8 | 13.6 | 10 |
| d_pull_100m | 437.8 | 28.1 | 426.1 | 407.1 | 475.2 | 5 |
| d_push_1000x4k | 234.7 | 51.3 | 201.4 | 193.4 | 305.2 | 5 |
| d_push_100m | 188.0 | 1.8 | 187.5 | 186.0 | 190.7 | 5 |
| d_screencap | 586.7 | 11.5 | 582.9 | 573.1 | 608.0 | 10 |
| d_shell_batch50 | 131.5 | 4.8 | 131.7 | 122.5 | 137.8 | 10 |
| d_shell_true | 7.8 | 1.0 | 7.5 | 6.7 | 10.2 | 30 |
| d_shell_x50 | 450.6 | 9.0 | 448.8 | 441.4 | 464.6 | 5 |
| d_uidump | 2118.2 | 117.8 | 2077.4 | 2040.2 | 2326.7 | 5 |
| h_devices | 15.7 | 0.5 | 15.6 | 14.8 | 16.7 | 30 |
| h_version | 15.5 | 0.6 | 15.5 | 14.3 | 17.1 | 30 |
