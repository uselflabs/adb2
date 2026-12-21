# screencap probe, bench/results/perf-audit-a32/20261221-094336-usb-a32-screencap

png cmp adb2 vs stock (stable pairs only): identical 5, different 0, tries 7

| `exec-out screencap -p` | pooled median ms | per-round median range | mean | sd/mean | n |
|---|---:|---:|---:|---:|---:|
| stock | 687.4 | 683.4-698.0 | 689.2 | 2% | 48 |
| adb2 | 667.8 | 664.0-676.6 | 669.1 | 2% | 48 |

ratio stock/adb2 (pooled medians): 1.029x
Non-zero exit codes during timing: none

## Device-side floors (stock adb, device clock)

| floor | median ms | min | max | n |
|---|---:|---:|---:|---:|
| `screencap -p >/dev/null` (capture + PNG encode) | 636 | 618 | 657 | 15 |
| `screencap >/dev/null` (capture, raw) | 252 | 239 | 271 | 15 |
| `exec-out cat` of a saved PNG (host wall, transfer + one round trip) | 62 | 55 | 69 | 10 |

png-bytes: 173349 raw-bytes: 10368016 png-file-bytes: 173369
