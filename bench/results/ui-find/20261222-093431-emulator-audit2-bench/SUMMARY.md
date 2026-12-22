# PR #181 audit, emulator TCP
failed: none

## stock1 stock2 --max-drift 15
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2055.7 | 2011.0 | 1.02× | -2.2 |
| ui_dump_cold | 2062.8 | 2052.4 | 1.01× | -0.5 |
| ui_dump_serve | 2016.8 | 2037.2 | 0.99× | +1.0 |
| ui_find | 2077.7 | 1997.3 | 1.04× | -3.9 |
| ui_pass_tty | 2027.0 | 2045.8 | 0.99× | +0.9 |
exit: 0

## adb2a adb2b --max-drift 15
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| host_adb2_version | 2.0 | 2.2 | 0.93× | +7.2 |
| host_bash_true | 2.8 | 3.3 | 0.86× | +16.2 |
| host_true | 1.1 | 1.3 | 0.79× | +26.3 |
| ui_dump | 9.9 | 11.1 | 0.89× | +12.8 |
| ui_dump_cold | 1242.2 | 1254.6 | 0.99× | +1.0 |
| ui_dump_cold_direct | 1249.5 | 1246.1 | 1.00× | -0.3 |
| ui_dump_direct | 7.9 | 12.7 | 0.62× | +61.4 |
| ui_dump_first_call | 1252.2 | 1420.9 | 0.88× | +13.5 |
| ui_dump_fresh40 | 10.1 | 14.1 | 0.72× | +39.2 |
| ui_dump_serve | 3.4 | 4.8 | 0.71× | +41.0 |
| ui_find | 10.2 | 16.0 | 0.64× | +56.3 |
| ui_find_serve | 3.4 | 4.3 | 0.78× | +28.7 |
| ui_pass_tty | 9.9 | 16.9 | 0.59× | +70.9 |

DRIFT > 15.0%: host_bash_true, host_true, ui_dump_direct, ui_dump_fresh40, ui_dump_serve, ui_find, ui_find_serve, ui_pass_tty
exit: 1

## stock1 adb2a
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2055.7 | 9.9 | 208.41× | -99.5 |
| ui_dump_cold | 2062.8 | 1242.2 | 1.66× | -39.8 |
| ui_dump_serve | 2016.8 | 3.4 | 594.77× | -99.8 |
| ui_find | 2077.7 | 10.2 | 203.11× | -99.5 |
| ui_pass_tty | 2027.0 | 9.9 | 205.63× | -99.5 |
| host_adb2_version | nan | 2.0 | n/a | n/a |
| host_bash_true | nan | 2.8 | n/a | n/a |
| host_true | nan | 1.1 | n/a | n/a |
| ui_dump_cold_direct | nan | 1249.5 | n/a | n/a |
| ui_dump_direct | nan | 7.9 | n/a | n/a |
| ui_dump_first_call | nan | 1252.2 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.1 | n/a | n/a |
| ui_find_serve | nan | 3.4 | n/a | n/a |
exit: 0

## stock1 adb2b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2055.7 | 11.1 | 184.69× | -99.5 |
| ui_dump_cold | 2062.8 | 1254.6 | 1.64× | -39.2 |
| ui_dump_serve | 2016.8 | 4.8 | 421.91× | -99.8 |
| ui_find | 2077.7 | 16.0 | 129.93× | -99.2 |
| ui_pass_tty | 2027.0 | 16.9 | 120.29× | -99.2 |
| host_adb2_version | nan | 2.2 | n/a | n/a |
| host_bash_true | nan | 3.3 | n/a | n/a |
| host_true | nan | 1.3 | n/a | n/a |
| ui_dump_cold_direct | nan | 1246.1 | n/a | n/a |
| ui_dump_direct | nan | 12.7 | n/a | n/a |
| ui_dump_first_call | nan | 1420.9 | n/a | n/a |
| ui_dump_fresh40 | nan | 14.1 | n/a | n/a |
| ui_find_serve | nan | 4.3 | n/a | n/a |
exit: 0

## stock2 adb2a
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2011.0 | 9.9 | 203.88× | -99.5 |
| ui_dump_cold | 2052.4 | 1242.2 | 1.65× | -39.5 |
| ui_dump_serve | 2037.2 | 3.4 | 600.81× | -99.8 |
| ui_find | 1997.3 | 10.2 | 195.25× | -99.5 |
| ui_pass_tty | 2045.8 | 9.9 | 207.53× | -99.5 |
| host_adb2_version | nan | 2.0 | n/a | n/a |
| host_bash_true | nan | 2.8 | n/a | n/a |
| host_true | nan | 1.1 | n/a | n/a |
| ui_dump_cold_direct | nan | 1249.5 | n/a | n/a |
| ui_dump_direct | nan | 7.9 | n/a | n/a |
| ui_dump_first_call | nan | 1252.2 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.1 | n/a | n/a |
| ui_find_serve | nan | 3.4 | n/a | n/a |
exit: 0

## stock2 adb2b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2011.0 | 11.1 | 180.68× | -99.4 |
| ui_dump_cold | 2052.4 | 1254.6 | 1.64× | -38.9 |
| ui_dump_serve | 2037.2 | 4.8 | 426.19× | -99.8 |
| ui_find | 1997.3 | 16.0 | 124.90× | -99.2 |
| ui_pass_tty | 2045.8 | 16.9 | 121.41× | -99.2 |
| host_adb2_version | nan | 2.2 | n/a | n/a |
| host_bash_true | nan | 3.3 | n/a | n/a |
| host_true | nan | 1.3 | n/a | n/a |
| ui_dump_cold_direct | nan | 1246.1 | n/a | n/a |
| ui_dump_direct | nan | 12.7 | n/a | n/a |
| ui_dump_first_call | nan | 1420.9 | n/a | n/a |
| ui_dump_fresh40 | nan | 14.1 | n/a | n/a |
| ui_find_serve | nan | 4.3 | n/a | n/a |
exit: 0
