# screencap probe, bench/results/perf-audit-a32/20261221-105056-usb-a32-floors-time

no cmp.txt

| `exec-out screencap -p` | pooled median ms | per-round median range | mean | sd/mean | n |
|---|---:|---:|---:|---:|---:|
Non-zero exit codes during timing: none

## Device-side floors (stock adb, device clock)

| floor | median ms | min | max | n |
|---|---:|---:|---:|---:|
| `:` between the two `date` calls (calibration: subtract from the rows below) | 17 | 15 | 23 | 15 |
| `screencap -p >/dev/null` (capture + PNG encode), date clock | 670 | 657 | 710 | 15 |
| `screencap >/dev/null` (capture, raw), date clock | 252 | 240 | 272 | 15 |
| mksh `time screencap -p >/dev/null` (real) | 650 | 630 | 680 | 15 |
| mksh `time screencap >/dev/null` (real) | 230 | 220 | 330 | 15 |
| `exec-out cat` of a saved PNG (host wall, transfer + one round trip) | 64 | 61 | 72 | 10 |

png-bytes: 219605 raw-bytes: 10368016 png-file-bytes: 219605
