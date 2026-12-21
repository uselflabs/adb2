# gated rounds, bench/results/perf-audit-a32/20261221-101732-usb-a32-gated

kept 5 of 16 tries

| workload | stock median ms [round range] (n) | adb2 median ms [round range] (n) | ratio stock/adb2 | sd/mean stock / adb2 |
|---|---:|---:|---:|---:|
| batch50 | 778.4 [760.2-791.1] (25) | 765.4 [733.3-773.8] (25) | 1.02x | 2% / 2% |
| dumpsys | 78.5 [74.8-84.9] (50) | 66.8 [60.7-69.6] (50) | 1.18x | 30% / 23% |
| pull100m | 3786.2 [3780.4-3941.8] (10) | 3793.4 [3784.0-3953.9] (10) | 1.00x | 2% / 3% |
| push1000 | 753.3 [747.8-799.0] (15) | 762.6 [746.9-818.1] (15) | 0.99x | 3% / 4% |
| push100m | 4689.4 [4681.0-4705.7] (10) | 4692.8 [4672.1-4710.9] (10) | 1.00x | 0% / 0% |
| x50 | 2435.0 [2406.0-2471.9] (15) | 1848.4 [1834.5-1867.8] (15) | 1.32x | 2% / 2% |

Non-zero exit codes during timing: none
