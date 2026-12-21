### resident hit: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 21.40 | 4.58 | 0.214 |
| 2 | 21.07 | 5.26 | 0.249 |
| 3 | 20.84 | 4.91 | 0.236 |
| 4 | 21.48 | 5.06 | 0.236 |
| 5 | 20.67 | 5.15 | 0.249 |
| 6 | 22.21 | 5.01 | 0.225 |
| 7 | 20.93 | 4.73 | 0.226 |
| 8 | 20.90 | 4.88 | 0.233 |
| 9 | 21.96 | 5.43 | 0.247 |
| 10 | 20.93 | 4.49 | 0.215 |

resident hit: median of per-round ratios 0.234, worst round 0.249, best 0.214; medians of round medians: stock 21.00 ms, adb2 4.96 ms; stock drift max/min 1.075

### no resident hit, stale record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 20.82 | 23.75 | 1.141 |
| 2 | 20.85 | 23.67 | 1.135 |
| 3 | 20.24 | 23.92 | 1.182 |
| 4 | 20.32 | 24.04 | 1.183 |
| 5 | 20.50 | 23.72 | 1.157 |
| 6 | 21.21 | 25.02 | 1.179 |
| 7 | 19.98 | 24.09 | 1.206 |
| 8 | 20.14 | 23.62 | 1.173 |
| 9 | 20.09 | 23.37 | 1.164 |
| 10 | 20.71 | 23.09 | 1.115 |

no resident hit, stale record (stock fallback): median of per-round ratios 1.168, worst round 1.206, best 1.115; medians of round medians: stock 20.41 ms, adb2 23.73 ms; stock drift max/min 1.062

### no resident hit, no record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 20.61 | 22.71 | 1.102 |
| 2 | 20.72 | 23.31 | 1.125 |
| 3 | 21.62 | 23.95 | 1.108 |
| 4 | 21.04 | 22.74 | 1.080 |
| 5 | 20.72 | 26.97 | 1.302 |
| 6 | 20.76 | 23.18 | 1.116 |
| 7 | 20.59 | 22.80 | 1.107 |
| 8 | 20.90 | 23.20 | 1.110 |
| 9 | 21.66 | 23.73 | 1.095 |
| 10 | 21.12 | 23.24 | 1.100 |

no resident hit, no record (stock fallback): median of per-round ratios 1.107, worst round 1.302, best 1.080; medians of round medians: stock 20.83 ms, adb2 23.22 ms; stock drift max/min 1.052

