# 20261221-025219

```
date: 2026-12-20T19:52:19Z
bin: target/release/adb2 label: adb2
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: emulator-5574
transport: emulator TCP
session: signoff-emu-20261221-025131
boot_id: f516c4fa-2987-4834-ac55-9bbd39089637
bin-sha256: ae740ae76362737d0cdddd954fb66e163be285df28f3f2d54dd48b6e562f362d
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 583.77s
host: Apple M2 Pro, loadavg { 4.01 7.65 7.96 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 21.1 | 3.0 | 21.6 | 16.8 | 26.2 | 10 |
| d_exec_out_true | 6.6 | 0.7 | 6.4 | 6.0 | 9.8 | 30 |
| d_getprop | 9.3 | 0.8 | 9.3 | 8.3 | 12.1 | 30 |
| d_pm_list | 15.9 | 0.6 | 15.9 | 15.2 | 17.2 | 10 |
| d_pull_100m | 495.5 | 17.1 | 493.9 | 477.9 | 522.2 | 5 |
| d_push_1000x4k | 212.4 | 2.6 | 212.0 | 209.3 | 216.1 | 5 |
| d_push_100m | 207.7 | 4.2 | 206.5 | 204.5 | 215.0 | 5 |
| d_screencap | 651.1 | 8.8 | 653.2 | 639.8 | 664.3 | 10 |
| d_shell_batch50 | 136.7 | 8.6 | 133.7 | 130.7 | 159.5 | 10 |
| d_shell_true | 7.2 | 0.8 | 7.0 | 6.3 | 9.7 | 30 |
| d_shell_x50 | 516.6 | 29.6 | 515.3 | 488.7 | 564.1 | 5 |
| d_uidump | 2067.3 | 11.3 | 2066.4 | 2055.1 | 2085.4 | 5 |
| h_devices | 2.8 | 0.7 | 2.6 | 2.3 | 6.1 | 30 |
| h_version | 16.3 | 0.5 | 16.4 | 15.3 | 17.1 | 30 |
