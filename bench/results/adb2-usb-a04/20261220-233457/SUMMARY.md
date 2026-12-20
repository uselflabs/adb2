# 20261220-233457

```
date: 2026-12-20T16:34:58Z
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
uptime: 2270436.89s
host: Apple M2 Pro, loadavg { 3.94 4.85 5.30 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 101.6 | 16.4 | 96.7 | 88.9 | 146.0 | 10 |
| d_exec_out_true | 28.7 | 0.7 | 28.6 | 27.5 | 31.1 | 30 |
| d_getprop | 42.8 | 1.5 | 42.8 | 40.5 | 45.3 | 30 |
| d_pm_list | 85.0 | 6.0 | 83.6 | 74.2 | 94.9 | 10 |
| d_pull_100m | 3882.4 | 201.0 | 3794.6 | 3782.8 | 4241.7 | 5 |
| d_push_1000x4k | 2514.8 | 40.2 | 2529.4 | 2444.5 | 2545.7 | 5 |
| d_push_100m | 3083.2 | 22.1 | 3077.8 | 3059.1 | 3115.7 | 5 |
| d_screencap | 866.6 | 34.4 | 876.3 | 804.2 | 905.2 | 10 |
| d_shell_batch50 | 1006.3 | 6.8 | 1006.0 | 994.8 | 1020.6 | 10 |
| d_shell_true | 27.4 | 3.0 | 27.2 | 22.3 | 41.0 | 30 |
| d_shell_x50 | 2201.2 | 101.5 | 2165.9 | 2135.0 | 2380.5 | 5 |
| d_uidump | 3015.3 | 105.0 | 3010.8 | 2872.7 | 3168.3 | 5 |
| h_devices | 2.4 | 0.1 | 2.4 | 2.2 | 2.6 | 30 |
| h_version | 16.0 | 0.6 | 16.1 | 14.7 | 17.0 | 30 |
