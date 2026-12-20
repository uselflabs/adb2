# 20261220-234442

```
date: 2026-12-20T16:44:43Z
bin: /private/tmp/claude-501/s/375343187251/scratchpad/a04/main/target/release/adb2 label: adb2-usb-a04
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: usb-a04
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: a04-20261220-231949
boot_id: 175c2eb5-6459-482e-ae7e-05ef0dd3515c
bin-sha256: 07de61cb21325bf45e72976f41dfd068798a8dbd95246b4303b2db3acd49f43c
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 14
uptime: 2271022.08s
host: Apple M2 Pro, loadavg { 3.86 5.36 5.37 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 96.8 | 4.2 | 96.0 | 91.4 | 104.4 | 10 |
| d_exec_out_true | 29.2 | 1.4 | 29.3 | 26.6 | 32.0 | 30 |
| d_getprop | 46.8 | 2.2 | 46.5 | 41.8 | 52.1 | 30 |
| d_pm_list | 88.4 | 5.3 | 88.4 | 78.4 | 98.9 | 10 |
| d_pull_100m | 3876.3 | 189.8 | 3791.6 | 3786.9 | 4215.7 | 5 |
| d_push_1000x4k | 2535.0 | 13.1 | 2542.2 | 2513.7 | 2544.8 | 5 |
| d_push_100m | 3060.8 | 15.3 | 3062.6 | 3043.1 | 3083.6 | 5 |
| d_screencap | 866.1 | 28.1 | 878.2 | 813.4 | 890.4 | 10 |
| d_shell_batch50 | 1003.6 | 15.1 | 1007.0 | 962.2 | 1016.8 | 10 |
| d_shell_true | 29.6 | 1.1 | 29.5 | 28.2 | 33.2 | 30 |
| d_shell_x50 | 2342.4 | 44.7 | 2332.2 | 2299.1 | 2405.8 | 5 |
| d_uidump | 3198.8 | 488.1 | 3003.1 | 2911.8 | 4068.9 | 5 |
| h_devices | 2.1 | 0.2 | 2.0 | 1.9 | 2.5 | 30 |
| h_version | 14.0 | 0.6 | 13.9 | 13.2 | 15.3 | 30 |
