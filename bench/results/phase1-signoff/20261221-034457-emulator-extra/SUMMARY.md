# extra probes, bench/results/phase1-signoff/20261221-034457-emulator-extra

Pooled median over all rounds (ms), per-round median range in brackets, sd/mean of the pooled samples.

| workload | stock | adb2 | adb2 --timeout 60000 | ratio stock/adb2 | timeout delta (ms) | noisy |
|---|---:|---:|---:|---:|---:|---|
| devices | 13.35 [12.42-15.24] (n=120) | 2.58 [2.15-2.83] (n=120) | 2.56 [2.13-2.82] (n=120) | 5.18x | -0.02 | - |
| exec_out_16M | 676.60 [649.69-783.82] (n=120) | 667.11 [632.03-778.12] (n=120) | 648.24 [633.25-776.67] (n=120) | 1.01x | -18.87 | - |
| exec_out_true | 17.40 [15.90-19.40] (n=120) | 6.23 [5.35-6.84] (n=120) | 6.16 [5.31-6.76] (n=120) | 2.79x | -0.06 | - |
| get_state | 13.40 [12.51-14.97] (n=120) | 15.27 [14.38-17.48] (n=120) | 15.81 [14.45-17.73] (n=120) | 0.88x | +0.54 | - |
| shell_true | 17.68 [16.60-19.70] (n=120) | 6.51 [5.72-7.12] (n=120) | 6.51 [5.82-7.17] (n=120) | 2.72x | -0.00 | - |
| version | 12.59 [11.93-14.43] (n=120) | 14.99 [14.04-16.72] (n=120) | 15.01 [14.21-17.02] (n=120) | 0.84x | +0.02 | - |

Non-zero exit codes during timing: none
