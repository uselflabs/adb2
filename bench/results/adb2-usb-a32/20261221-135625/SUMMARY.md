# 20261221-135625

```
date: 2026-12-21T06:56:26Z
bin: target/release/adb2 label: adb2-usb-a32
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: RF8R50RWC5H
transport: USB (usb:2-1)
usb-link: 480 Mb/s
session: rebase-20261221-135345-RF8R50RWC5H
boot_id: 2457c617-d13c-42f4-82a0-2627e860fd91
bin-sha256: d5fc199bc9d55fb107b12971c80dd8dc44ca8366b357ac3c55d890a06d2b3c29
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 13
uptime: 3644935.04s
host: Apple M2 Pro, loadavg { 4.88 5.20 5.55 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 64.7 | 5.4 | 66.1 | 55.0 | 71.8 | 10 |
| d_exec_out_true | 24.7 | 6.8 | 23.1 | 15.5 | 46.2 | 30 |
| d_getprop | 32.9 | 6.0 | 31.7 | 25.5 | 51.8 | 30 |
| d_pm_list | 70.8 | 4.5 | 72.2 | 62.6 | 76.0 | 10 |
| d_pull_100m | 3897.1 | 147.8 | 4003.1 | 3732.2 | 4008.0 | 5 |
| d_push_1000x4k | 751.6 | 8.4 | 752.3 | 740.1 | 760.6 | 5 |
| d_push_100m | 4638.9 | 27.1 | 4639.6 | 4605.6 | 4674.0 | 5 |
| d_screencap | 703.9 | 10.7 | 705.1 | 683.5 | 723.0 | 10 |
| d_shell_batch50 | 736.1 | 28.3 | 742.5 | 685.2 | 768.2 | 10 |
| d_shell_true | 25.7 | 7.6 | 23.3 | 16.4 | 47.8 | 30 |
| d_shell_x50 | 1668.8 | 15.4 | 1673.5 | 1642.4 | 1681.8 | 5 |
| d_uidump | 2522.9 | 23.0 | 2525.2 | 2487.8 | 2548.8 | 5 |
| h_devices | 2.7 | 0.2 | 2.7 | 2.5 | 3.2 | 30 |
| h_version | 17.0 | 0.5 | 17.0 | 16.0 | 18.1 | 30 |
