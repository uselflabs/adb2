| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| d_dumpsys_window | 30.4 | 27.9 | 1.09× | -8.4 |
| d_exec_out_true | 19.5 | 19.3 | 1.01× | -1.0 |
| d_getprop | 22.5 | 22.4 | 1.01× | -0.6 |
| d_pm_list | 27.6 | 29.1 | 0.95× | +5.1 |
| d_pull_100m | 485.1 | 664.6 | 0.73× | +37.0 |
| d_push_1000x4k | 223.1 | 219.6 | 1.02× | -1.6 |
| d_push_100m | 201.0 | 260.3 | 0.77× | +29.5 |
| d_screencap | 632.7 | 640.9 | 0.99× | +1.3 |
| d_shell_batch50 | 151.0 | 192.0 | 0.79× | +27.1 |
| d_shell_true | 22.0 | 20.8 | 1.06× | -5.4 |
| d_shell_x50 | 1118.3 | 1166.1 | 0.96× | +4.3 |
| d_uidump | 2083.4 | 2094.9 | 0.99× | +0.6 |
| h_devices | 14.7 | 14.7 | 1.00× | -0.4 |
| h_version | 14.9 | 14.1 | 1.06× | -5.7 |

DRIFT > 15.0%: d_pull_100m, d_push_100m, d_shell_batch50
exit 1
