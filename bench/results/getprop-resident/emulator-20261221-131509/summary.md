### resident hit: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 18.81 | 4.14 | 0.220 |
| 2 | 18.75 | 4.37 | 0.233 |
| 3 | 18.98 | 4.20 | 0.221 |
| 4 | 18.95 | 4.40 | 0.232 |
| 5 | 19.20 | 4.41 | 0.230 |
| 6 | 18.83 | 4.16 | 0.221 |
| 7 | 19.33 | 4.33 | 0.224 |
| 8 | 19.32 | 4.32 | 0.224 |
| 9 | 19.25 | 4.15 | 0.216 |
| 10 | 18.56 | 4.28 | 0.231 |

resident hit: median of per-round ratios 0.224, worst round 0.233, best 0.216; medians of round medians: stock 18.96 ms, adb2 4.30 ms; stock drift max/min 1.041

### no resident hit, stale record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 19.78 | 22.46 | 1.135 |
| 2 | 18.50 | 22.08 | 1.193 |
| 3 | 18.69 | 21.59 | 1.155 |
| 4 | 19.12 | 22.13 | 1.157 |
| 5 | 18.49 | 22.05 | 1.192 |
| 6 | 18.80 | 22.60 | 1.202 |
| 7 | 18.79 | 21.54 | 1.147 |
| 8 | 19.00 | 21.31 | 1.121 |
| 9 | 19.36 | 21.49 | 1.110 |
| 10 | 20.01 | 21.96 | 1.097 |

no resident hit, stale record (stock fallback): median of per-round ratios 1.151, worst round 1.202, best 1.097; medians of round medians: stock 18.90 ms, adb2 22.00 ms; stock drift max/min 1.082

### no resident hit, no record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 18.88 | 21.17 | 1.121 |
| 2 | 18.77 | 21.05 | 1.121 |
| 3 | 18.40 | 21.04 | 1.144 |
| 4 | 19.11 | 21.74 | 1.138 |
| 5 | 18.72 | 20.84 | 1.113 |
| 6 | 19.68 | 21.65 | 1.101 |
| 7 | 19.29 | 21.34 | 1.107 |
| 8 | 19.10 | 21.48 | 1.125 |
| 9 | 18.82 | 20.68 | 1.099 |
| 10 | 20.28 | 20.89 | 1.030 |

no resident hit, no record (stock fallback): median of per-round ratios 1.117, worst round 1.144, best 1.030; medians of round medians: stock 18.99 ms, adb2 21.11 ms; stock drift max/min 1.103

