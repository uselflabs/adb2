## -N mode (no shell): hit vs native vs stock, medians per round (ms)

| round | stock | adb2 native | resident hit | hit/native | hit/stock | native/stock |
|---|---|---|---|---|---|---|
| 1 | 58.56 | 47.44 | 8.26 | 0.174 | 0.141 | 0.810 |
| 2 | 58.24 | 46.99 | 8.63 | 0.184 | 0.148 | 0.807 |
| 3 | 53.73 | 42.27 | 6.83 | 0.162 | 0.127 | 0.787 |
| 4 | 57.96 | 48.29 | 9.39 | 0.195 | 0.162 | 0.833 |
| 5 | 58.05 | 48.93 | 8.98 | 0.184 | 0.155 | 0.843 |
| 6 | 55.67 | 44.07 | 8.18 | 0.186 | 0.147 | 0.792 |
| 7 | 58.70 | 47.19 | 7.05 | 0.149 | 0.120 | 0.804 |
| 8 | 58.67 | 48.17 | 8.87 | 0.184 | 0.151 | 0.821 |
| 9 | 57.87 | 48.45 | 9.01 | 0.186 | 0.156 | 0.837 |
| 10 | 58.80 | 48.80 | 8.93 | 0.183 | 0.152 | 0.830 |

hit/native: median of rounds 0.184, best 0.149, worst round 0.195 (bar: median <= 0.60)
hit/stock:  median of rounds 0.150, worst round 0.162
native/stock: median of rounds 0.816, worst round 0.843
stock median drift across rounds: max/min = 1.094 (adb-bench: <= 1.15)
medians of round medians (ms): stock 58.14, native 47.80, hit 8.75

## sh mode with a per-run prepare: miss path (ms)

| round | sh stock | sh native | miss trigger | miss control | control_b | trigger-control | A/A control_b-control | control-native |
|---|---|---|---|---|---|---|---|---|
| 1 | 57.38 | 44.55 | 49.11 | 48.13 | 48.56 | +0.98 | +0.43 | +3.58 |
| 2 | 57.25 | 45.23 | 49.08 | 48.57 | 48.28 | +0.50 | -0.29 | +3.35 |
| 3 | 57.53 | 44.46 | 48.40 | 48.65 | 47.36 | -0.25 | -1.30 | +4.19 |
| 4 | 57.40 | 44.72 | 49.03 | 47.11 | 48.03 | +1.92 | +0.92 | +2.39 |
| 5 | 56.89 | 43.72 | 48.97 | 48.48 | 48.29 | +0.49 | -0.18 | +4.76 |
| 6 | 57.70 | 44.70 | 47.82 | 47.00 | 47.32 | +0.83 | +0.32 | +2.30 |
| 7 | 57.40 | 44.35 | 48.50 | 47.70 | 47.82 | +0.80 | +0.12 | +3.35 |
| 8 | 57.94 | 45.47 | 49.32 | 48.09 | 48.80 | +1.23 | +0.71 | +2.62 |
| 9 | 56.55 | 44.46 | 48.50 | 48.57 | 47.51 | -0.07 | -1.06 | +4.11 |
| 10 | 58.38 | 45.25 | 49.03 | 48.68 | 48.23 | +0.35 | -0.45 | +3.43 |

background start adds (trigger - control): median 0.65 ms, worst round 1.92 ms (bar: <= 1 ms)
A/A noise floor (control_b - control): median -0.03 ms, range -1.30 .. +0.92 ms
miss cost over native (control - sh native): median +3.39 ms; miss trigger / sh stock: median 0.853

## proofs

prep_trigger: runs 2..N with killed=1: 140/140; stale locks: 0
prep_control: runs 2..N with killed=0: 140/140; stale locks: 0
prep_control_b: runs 2..N with killed=0: 140/140; stale locks: 0
prep_sh_adb2: runs 2..N with killed=0: 140/140; stale locks: 0
prep_sh_stock: runs 2..N with killed=0: 140/140; stale locks: 0
via_trigger.log: 150 lines, 'via: agent' lines: 0, distinct: ['via: shell-v2']
via_control.log: 150 lines, 'via: agent' lines: 0, distinct: ['via: shell-v2']
via_control_b.log: 150 lines, 'via: agent' lines: 0, distinct: ['via: shell-v2']
per-round post-hit checks: 10 ok, 0 failed
noise > 25% sd/mean: none
