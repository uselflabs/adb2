# 20261220-171429

```
date: 2026-12-20T10:14:30Z
bin: target/release/adbx label: harness-check/adbx-stub
adbx 0.0.1
serial: emulator-5580
transport: emulator TCP
android: 17
uptime: 140.28s
host: Apple M2 Pro, loadavg { 6.59 5.31 5.34 }
```

| bench | mean ms | stddev | median | min | max | runs |
|---|---:|---:|---:|---:|---:|---:|
| h_version | 2.3 | 0.4 | 2.2 | 1.9 | 4.0 | 30 |
| d_dumpsys_window | n/a — verification failed: target/release/adbx -s emulator-5580 shell dumpsys window w | | | | | |
| d_exec_out_true | n/a — verification failed: [ "$(target/release/adbx -s emulator-5580 exec-out 'true; e | | | | | |
| d_getprop | n/a — verification failed: same_stdout 'target/release/adbx -s emulator-5580 shell get | | | | | |
| d_pm_list | n/a — verification failed: diff <(target/release/adbx -s emulator-5580 shell pm list p | | | | | |
| d_pull_100m | n/a — verification failed: adb -s emulator-5580 push bench/fixtures/big-100m.bin /data | | | | | |
| d_push_1000x4k | n/a — verification failed: adb -s emulator-5580 shell rm -rf /data/local/tmp/adbx-benc | | | | | |
| d_push_100m | n/a — verification failed: target/release/adbx -s emulator-5580 push bench/fixtures/bi | | | | | |
| d_screencap | n/a — verification failed: target/release/adbx -s emulator-5580 exec-out screencap -p  | | | | | |
| d_shell_batch50 | n/a — verification failed: same_stdout "target/release/adbx -s emulator-5580 shell 'fo | | | | | |
| d_shell_true | n/a — verification failed: [ "$(target/release/adbx -s emulator-5580 shell 'true; echo | | | | | |
| d_shell_x50 | n/a — verification failed: same_stdout 'target/release/adbx -s emulator-5580 shell get | | | | | |
| d_uidump | n/a — verification failed: target/release/adbx -s emulator-5580 exec-out uiautomator d | | | | | |
| h_devices | n/a — verification failed: same_stdout 'target/release/adbx devices' | | | | | |
