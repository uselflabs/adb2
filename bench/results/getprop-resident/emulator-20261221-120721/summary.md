### resident hit: `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 19.05 | 4.37 | 0.229 |
| 2 | 18.86 | 4.54 | 0.241 |
| 3 | 19.19 | 4.31 | 0.225 |
| 4 | 18.49 | 4.48 | 0.242 |
| 5 | 19.01 | 4.40 | 0.231 |
| 6 | 18.65 | 4.61 | 0.247 |
| 7 | 19.49 | 4.43 | 0.227 |
| 8 | 19.42 | 4.37 | 0.225 |
| 9 | 20.72 | 4.60 | 0.222 |
| 10 | 25.30 | 4.40 | 0.174 |

resident hit: median of per-round ratios 0.228, worst round 0.247, best 0.174; medians of round medians: stock 19.12 ms, adb2 4.42 ms; stock drift max/min 1.369

### no resident hit, stale record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 19.07 | 22.44 | 1.177 |
| 2 | 19.30 | 22.70 | 1.177 |
| 3 | 19.35 | 22.35 | 1.155 |
| 4 | 19.10 | 21.87 | 1.145 |
| 5 | 18.85 | 22.28 | 1.182 |
| 6 | 18.81 | 22.46 | 1.194 |
| 7 | 18.93 | 22.85 | 1.207 |
| 8 | 19.37 | 22.44 | 1.159 |
| 9 | 23.13 | 26.00 | 1.124 |
| 10 | 19.97 | 23.22 | 1.163 |

no resident hit, stale record (stock fallback): median of per-round ratios 1.170, worst round 1.207, best 1.124; medians of round medians: stock 19.20 ms, adb2 22.45 ms; stock drift max/min 1.230

### no resident hit, no record (stock fallback): `adb2 -s S agent getprop P` (default route) vs `adb -s S shell getprop P`

| round | stock ms | adb2 ms | adb2/stock |
|---|---|---|---|
| 1 | 19.10 | 21.56 | 1.129 |
| 2 | 19.22 | 21.90 | 1.140 |
| 3 | 18.68 | 21.80 | 1.168 |
| 4 | 19.09 | 21.52 | 1.127 |
| 5 | 19.08 | 21.17 | 1.110 |
| 6 | 19.29 | 21.47 | 1.113 |
| 7 | 19.33 | 21.76 | 1.125 |
| 8 | 19.95 | 23.50 | 1.178 |
| 9 | 24.25 | 26.02 | 1.073 |
| 10 | 19.37 | 21.71 | 1.121 |

no resident hit, no record (stock fallback): median of per-round ratios 1.126, worst round 1.178, best 1.073; medians of round medians: stock 19.26 ms, adb2 21.73 ms; stock drift max/min 1.298

