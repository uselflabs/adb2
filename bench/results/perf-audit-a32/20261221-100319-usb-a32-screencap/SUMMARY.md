# screencap probe, bench/results/perf-audit-a32/20261221-100319-usb-a32-screencap

png cmp adb2 vs stock (stable pairs only): identical 5, different 0, tries 5

| `exec-out screencap -p` | pooled median ms | per-round median range | mean | sd/mean | n |
|---|---:|---:|---:|---:|---:|
| stock | 687.3 | 680.1-690.7 | 687.4 | 1% | 48 |
| adb2 | 667.9 | 661.1-672.8 | 667.2 | 2% | 48 |

ratio stock/adb2 (pooled medians): 1.029x
Non-zero exit codes during timing: none

## Device-side floors (stock adb, device clock)

| floor | median ms | min | max | n |
|---|---:|---:|---:|---:|
| `screencap -p >/dev/null` (capture + PNG encode) | 638 | 625 | 646 | 15 |
| `screencap >/dev/null` (capture, raw) | 249 | 239 | 257 | 15 |
| `exec-out cat` of a saved PNG (host wall, transfer + one round trip) | 64 | 61 | 71 | 10 |

png-bytes: 172614 raw-bytes: 10368016 png-file-bytes: 172614
