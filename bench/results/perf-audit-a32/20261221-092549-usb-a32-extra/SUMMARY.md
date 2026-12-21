# extra probes, bench/results/perf-audit-a32/20261221-092549-usb-a32-extra

Pooled median over all rounds (ms), per-round median range in brackets, sd/mean of the pooled samples.

| workload | stock | adb2 | adb2 --timeout 60000 | ratio stock/adb2 | timeout delta (ms) | noisy |
|---|---:|---:|---:|---:|---:|---|
| devices | 12.53 [12.09-13.96] (n=80) | 2.37 [2.19-3.95] (n=80) | 2.45 [2.12-3.86] (n=80) | 5.29x | +0.08 | adb2 sd/mean 31% |
| exec_out_16M | 1310.44 [1210.39-1335.42] (n=80) | 1300.66 [1281.86-1319.96] (n=70) | 1292.14 [1200.25-1304.37] (n=80) | 1.01x | -8.52 | - |
| exec_out_true | 36.13 [32.54-42.10] (n=80) | 22.32 [19.86-24.33] (n=80) | 23.39 [19.62-26.49] (n=80) | 1.62x | +1.07 | - |
| get_state | 13.07 [11.94-13.72] (n=80) | 15.41 [14.48-17.70] (n=80) | 15.41 [14.26-17.36] (n=80) | 0.85x | +0.01 | - |
| shell_true | 35.10 [31.40-46.55] (n=80) | 20.55 [19.38-23.06] (n=80) | 21.91 [19.38-26.03] (n=80) | 1.71x | +1.35 | - |
| version | 12.82 [12.17-18.09] (n=80) | 14.95 [13.57-27.43] (n=80) | 14.76 [13.82-23.61] (n=80) | 0.86x | -0.19 | adb2 sd/mean 27% |

Non-zero exit codes during timing: none
