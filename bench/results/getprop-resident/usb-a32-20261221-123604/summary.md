### resident hit: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 44.20 | 5.72 | 0.129 |
| 2 | 44.95 | 5.81 | 0.129 |
| 3 | 46.41 | 5.90 | 0.127 |
| 4 | 44.92 | 6.33 | 0.141 |
| 5 | 45.61 | 6.23 | 0.137 |
| 6 | 42.67 | 5.71 | 0.134 |
| 7 | 45.95 | 6.88 | 0.150 |
| 8 | 45.99 | 6.37 | 0.138 |
| 9 | 47.13 | 5.94 | 0.126 |
| 10 | 45.47 | 5.74 | 0.126 |

resident hit: median of per-round ratios 0.132, worst round 0.150, best 0.126; medians of round medians: stock 45.54 ms, adb2 5.92 ms; stock drift max/min 1.105

### no resident hit, stale record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 44.77 | 49.55 | 1.107 |
| 2 | 46.60 | 48.07 | 1.031 |
| 3 | 45.63 | 48.15 | 1.055 |
| 4 | 46.21 | 49.95 | 1.081 |
| 5 | 45.66 | 48.96 | 1.072 |
| 6 | 45.10 | 49.27 | 1.092 |
| 7 | 45.02 | 50.85 | 1.130 |
| 8 | 44.65 | 47.96 | 1.074 |
| 9 | 48.43 | 49.33 | 1.019 |
| 10 | 43.47 | 50.38 | 1.159 |

no resident hit, stale record (stock fallback): median of per-round ratios 1.078, worst round 1.159, best 1.019; medians of round medians: stock 45.37 ms, adb2 49.30 ms; stock drift max/min 1.114

### no resident hit, no record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 44.02 | 47.35 | 1.076 |
| 2 | 44.57 | 48.87 | 1.097 |
| 3 | 48.62 | 49.92 | 1.027 |
| 4 | 47.52 | 46.81 | 0.985 |
| 5 | 44.81 | 47.76 | 1.066 |
| 6 | 46.00 | 46.91 | 1.020 |
| 7 | 46.54 | 47.87 | 1.029 |
| 8 | 45.36 | 45.95 | 1.013 |
| 9 | 44.31 | 46.83 | 1.057 |
| 10 | 44.85 | 47.52 | 1.060 |

no resident hit, no record (stock fallback): median of per-round ratios 1.043, worst round 1.097, best 0.985; medians of round medians: stock 45.11 ms, adb2 47.44 ms; stock drift max/min 1.105

