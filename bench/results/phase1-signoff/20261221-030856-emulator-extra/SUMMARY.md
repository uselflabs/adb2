# extra probes, bench/results/phase1-signoff/20261221-030856-emulator-extra

Pooled median over all rounds (ms), per-round median range in brackets, sd/mean of the pooled samples.

| workload | stock | adb2 | adb2 --timeout 60000 | ratio stock/adb2 | timeout delta (ms) | noisy |
|---|---:|---:|---:|---:|---:|---|
| devices | 12.97 [12.18-14.74] (n=120) | 2.39 [2.13-2.60] (n=120) | 2.32 [2.11-2.78] (n=120) | 5.43x | -0.07 | - |
| exec_out_16M | 697.78 [649.68-800.61] (n=120) | 772.65 [640.44-801.31] (n=120) | 766.49 [564.63-848.09] (n=120) | 0.90x | -6.16 | - |
| exec_out_true | 17.27 [16.16-21.41] (n=120) | 6.18 [5.44-7.27] (n=120) | 6.27 [5.45-7.99] (n=120) | 2.80x | +0.10 | - |
| get_state | 13.45 [12.58-15.17] (n=120) | 15.85 [14.63-17.23] (n=120) | 16.32 [14.55-17.46] (n=120) | 0.85x | +0.47 | - |
| shell_true | 17.22 [16.45-19.92] (n=120) | 6.29 [5.80-9.84] (n=120) | 6.20 [5.93-9.12] (n=120) | 2.74x | -0.09 | adb2 sd/mean 56% |
| version | 12.47 [11.99-14.20] (n=120) | 14.68 [13.74-16.76] (n=120) | 14.84 [14.09-17.01] (n=120) | 0.85x | +0.16 | - |

Non-zero exit codes during timing: none
