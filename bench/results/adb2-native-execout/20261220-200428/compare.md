## stock-a vs stock-b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| d_dumpsys_window | 30.2 | 27.7 | 1.09× | -8.3 |
| d_exec_out_true | 18.2 | 18.5 | 0.98× | +1.7 |
| d_getprop | 19.9 | 20.8 | 0.96× | +4.7 |
| d_pm_list | 32.7 | 27.7 | 1.18× | -15.3 |
| d_pull_100m | 487.7 | 453.6 | 1.08× | -7.0 |
| d_push_1000x4k | 247.2 | 203.8 | 1.21× | -17.6 |
| d_push_100m | 266.2 | 195.9 | 1.36× | -26.4 |
| d_screencap | 650.6 | 594.4 | 1.09× | -8.6 |
| d_shell_batch50 | 137.3 | 140.8 | 0.98× | +2.5 |
| d_shell_true | 17.8 | 19.3 | 0.92× | +8.3 |
| d_shell_x50 | 1139.0 | 1062.7 | 1.07× | -6.7 |
| d_uidump | 2101.8 | 2120.3 | 0.99× | +0.9 |
| h_devices | 13.6 | 13.9 | 0.98× | +2.3 |
| h_version | 13.4 | 13.6 | 0.99× | +1.2 |

DRIFT > 15.0%: d_pm_list, d_push_1000x4k, d_push_100m

## stock-a vs adb2
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| d_dumpsys_window | 30.2 | 15.5 | 1.95× | -48.8 |
| d_exec_out_true | 18.2 | 6.4 | 2.84× | -64.7 |
| d_getprop | 19.9 | 8.5 | 2.33× | -57.1 |
| d_pm_list | 32.7 | 14.4 | 2.26× | -55.8 |
| d_pull_100m | 487.7 | 558.5 | 0.87× | +14.5 |
| d_push_1000x4k | 247.2 | 215.8 | 1.15× | -12.7 |
| d_push_100m | 266.2 | 439.3 | 0.61× | +65.0 |
| d_screencap | 650.6 | 593.2 | 1.10× | -8.8 |
| d_shell_batch50 | 137.3 | 141.6 | 0.97× | +3.1 |
| d_shell_true | 17.8 | 6.7 | 2.68× | -62.6 |
| d_shell_x50 | 1139.0 | 453.4 | 2.51× | -60.2 |
| d_uidump | 2101.8 | 2086.4 | 1.01× | -0.7 |
| h_devices | 13.6 | 2.3 | 5.83× | -82.9 |
| h_version | 13.4 | 15.7 | 0.85× | +17.1 |

## stock-b vs adb2
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| d_dumpsys_window | 27.7 | 15.5 | 1.79× | -44.2 |
| d_exec_out_true | 18.5 | 6.4 | 2.88× | -65.3 |
| d_getprop | 20.8 | 8.5 | 2.44× | -59.0 |
| d_pm_list | 27.7 | 14.4 | 1.92× | -47.9 |
| d_pull_100m | 453.6 | 558.5 | 0.81× | +23.1 |
| d_push_1000x4k | 203.8 | 215.8 | 0.94× | +5.9 |
| d_push_100m | 195.9 | 439.3 | 0.45× | +124.2 |
| d_screencap | 594.4 | 593.2 | 1.00× | -0.2 |
| d_shell_batch50 | 140.8 | 141.6 | 0.99× | +0.6 |
| d_shell_true | 19.3 | 6.7 | 2.90× | -65.5 |
| d_shell_x50 | 1062.7 | 453.4 | 2.34× | -57.3 |
| d_uidump | 2120.3 | 2086.4 | 1.02× | -1.6 |
| h_devices | 13.9 | 2.3 | 5.97× | -83.2 |
| h_version | 13.6 | 15.7 | 0.86× | +15.7 |
