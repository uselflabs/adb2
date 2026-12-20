# extra probes, bench/results/phase1-signoff/20261221-033406-usb-a04-extra

Pooled median over all rounds (ms), per-round median range in brackets, sd/mean of the pooled samples.

| workload | stock | adb2 | adb2 --timeout 60000 | ratio stock/adb2 | timeout delta (ms) | noisy |
|---|---:|---:|---:|---:|---:|---|
| devices | 12.76 [11.97-13.51] (n=80) | 2.44 [2.07-3.41] (n=80) | 2.40 [2.07-3.55] (n=80) | 5.22x | -0.04 | - |
| exec_out_16M | 1382.53 [1312.47-1403.44] (n=80) | 1369.63 [1354.30-1394.84] (n=80) | 1370.01 [1332.58-1381.55] (n=80) | 1.01x | +0.38 | - |
| exec_out_true | 42.14 [39.51-44.16] (n=80) | 30.01 [28.37-31.91] (n=80) | 30.46 [28.53-32.17] (n=80) | 1.40x | +0.44 | - |
| get_state | 12.47 [11.73-13.46] (n=80) | 14.74 [14.17-15.71] (n=80) | 14.61 [13.99-15.88] (n=80) | 0.85x | -0.13 | - |
| shell_true | 41.40 [38.98-42.56] (n=80) | 29.44 [27.36-30.39] (n=80) | 29.37 [27.57-31.40] (n=80) | 1.41x | -0.06 | - |
| version | 12.10 [11.69-13.32] (n=80) | 14.20 [13.65-15.08] (n=80) | 14.27 [13.67-15.35] (n=80) | 0.85x | +0.07 | - |

Non-zero exit codes during timing: none
