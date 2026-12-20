# 20261220-195823

```
date: 2026-12-20T12:58:27Z
bin: adb label: stock-adb-usb
Android Debug Bridge version 1.0.41
Version 37.0.0-14910828
serial: R5CX90W6V6W
transport: USB (usb:1-1)
usb-link: 480 Mb/s
session: pa22-usb-20261220
boot_id: 24dcaa69-4ac0-4d44-8f70-bca0d2a2d1f4
bin-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
stock-sha256: 5759ea07285e5a5b66d84f489c118a3fa3998e69cd37725e5a3dc7cbe0597278
android: 17
uptime: 279596.76s
host: Apple M2 Pro, loadavg { 2.93 5.93 8.01 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| d_dumpsys_window | 92.2 | 9.9 | 90.1 | 80.0 | 112.4 | 10 |
| d_exec_out_true | 42.5 | 3.3 | 41.5 | 37.6 | 49.4 | 30 |
| d_getprop | 63.1 | 7.2 | 62.1 | 53.6 | 80.8 | 30 |
| d_pm_list | 97.1 | 15.9 | 93.1 | 82.3 | 135.0 | 10 |
| d_pull_100m | 2589.2 | 140.7 | 2493.8 | 2479.9 | 2743.4 | 5 |
| d_push_1000x4k | 522.8 | 11.8 | 519.5 | 510.5 | 542.4 | 5 |
| d_push_100m | 2911.2 | 22.4 | 2911.7 | 2885.8 | 2939.2 | 5 |
| d_screencap | 544.0 | 9.3 | 544.3 | 530.7 | 561.7 | 10 |
| d_shell_batch50 | 1137.0 | 28.3 | 1124.3 | 1105.1 | 1182.9 | 10 |
| d_shell_true | 51.7 | 7.9 | 51.2 | 39.9 | 74.8 | 30 |
| d_shell_x50 | 2874.7 | 133.8 | 2898.7 | 2732.4 | 3003.7 | 5 |
| d_uidump | 2229.9 | 26.0 | 2222.6 | 2201.9 | 2272.3 | 5 |
| h_devices | 13.5 | 0.6 | 13.5 | 12.5 | 15.5 | 30 |
| h_version | 13.1 | 0.4 | 13.1 | 12.1 | 14.6 | 30 |
