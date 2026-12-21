### resident hit: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 47.96 | 6.06 | 0.126 |
| 2 | 48.41 | 5.21 | 0.108 |
| 3 | 43.33 | 6.08 | 0.140 |
| 4 | 44.37 | 6.60 | 0.149 |
| 5 | 44.09 | 6.55 | 0.149 |
| 6 | 44.30 | 5.99 | 0.135 |
| 7 | 47.03 | 6.76 | 0.144 |
| 8 | 44.33 | 5.90 | 0.133 |
| 9 | 44.99 | 6.35 | 0.141 |
| 10 | 48.55 | 5.93 | 0.122 |

resident hit: median of per-round ratios 0.138, worst round 0.149, best 0.108; medians of round medians: stock 44.68 ms, adb2 6.07 ms; stock drift max/min 1.121

### no resident hit, stale record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 43.98 | 47.29 | 1.075 |
| 2 | 42.01 | 48.62 | 1.157 |
| 3 | 45.12 | 50.41 | 1.117 |
| 4 | 43.40 | 48.28 | 1.112 |
| 5 | 43.09 | 49.75 | 1.155 |
| 6 | 46.02 | 48.17 | 1.047 |
| 7 | 47.54 | 51.38 | 1.081 |
| 8 | 43.61 | 49.59 | 1.137 |
| 9 | 42.54 | 49.64 | 1.167 |
| 10 | 44.99 | 52.25 | 1.161 |

no resident hit, stale record (stock fallback): median of per-round ratios 1.127, worst round 1.167, best 1.047; medians of round medians: stock 43.79 ms, adb2 49.61 ms; stock drift max/min 1.132

### no resident hit, no record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 47.63 | 46.44 | 0.975 |
| 2 | 43.19 | 47.53 | 1.100 |
| 3 | 44.33 | 46.60 | 1.051 |
| 4 | 44.19 | 45.07 | 1.020 |
| 5 | 44.61 | 46.18 | 1.035 |
| 6 | 45.01 | 45.36 | 1.008 |
| 7 | 48.05 | 46.51 | 0.968 |
| 8 | 44.24 | 44.85 | 1.014 |
| 9 | 45.77 | 48.93 | 1.069 |
| 10 | 47.27 | 48.42 | 1.024 |

no resident hit, no record (stock fallback): median of per-round ratios 1.022, worst round 1.100, best 0.968; medians of round medians: stock 44.81 ms, adb2 46.48 ms; stock drift max/min 1.112

