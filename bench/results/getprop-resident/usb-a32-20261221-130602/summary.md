### resident hit: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 44.28 | 7.12 | 0.161 |
| 2 | 46.12 | 5.94 | 0.129 |
| 3 | 44.86 | 5.82 | 0.130 |
| 4 | 45.60 | 6.80 | 0.149 |
| 5 | 44.63 | 5.53 | 0.124 |
| 6 | 46.86 | 6.53 | 0.139 |
| 7 | 45.28 | 6.49 | 0.143 |
| 8 | 44.16 | 6.68 | 0.151 |
| 9 | 46.67 | 6.78 | 0.145 |
| 10 | 46.82 | 6.06 | 0.129 |

resident hit: median of per-round ratios 0.141, worst round 0.161, best 0.124; medians of round medians: stock 45.44 ms, adb2 6.51 ms; stock drift max/min 1.061

### no resident hit, stale record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 45.54 | 48.13 | 1.057 |
| 2 | 43.24 | 48.61 | 1.124 |
| 3 | 45.16 | 48.91 | 1.083 |
| 4 | 42.87 | 49.62 | 1.157 |
| 5 | 43.67 | 52.36 | 1.199 |
| 6 | 45.16 | 51.25 | 1.135 |
| 7 | 45.02 | 50.45 | 1.121 |
| 8 | 46.31 | 50.63 | 1.093 |
| 9 | 45.38 | 49.62 | 1.094 |
| 10 | 45.32 | 49.38 | 1.090 |

no resident hit, stale record (stock fallback): median of per-round ratios 1.107, worst round 1.199, best 1.057; medians of round medians: stock 45.16 ms, adb2 49.62 ms; stock drift max/min 1.080

### no resident hit, no record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 45.86 | 47.73 | 1.041 |
| 2 | 48.03 | 48.57 | 1.011 |
| 3 | 44.36 | 48.78 | 1.100 |
| 4 | 48.55 | 46.99 | 0.968 |
| 5 | 44.23 | 44.82 | 1.013 |
| 6 | 46.62 | 49.65 | 1.065 |
| 7 | 45.42 | 49.13 | 1.082 |
| 8 | 43.99 | 49.25 | 1.120 |
| 9 | 44.45 | 47.68 | 1.073 |
| 10 | 47.38 | 47.31 | 0.999 |

no resident hit, no record (stock fallback): median of per-round ratios 1.053, worst round 1.120, best 0.968; medians of round medians: stock 45.64 ms, adb2 48.15 ms; stock drift max/min 1.104

