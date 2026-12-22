# PR #181 audit, emulator TCP
failed: none

## stock1 stock2 --max-drift 15
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 1982.1 | 2048.2 | 0.97× | +3.3 |
| ui_dump_cold | 1982.3 | 2019.7 | 0.98× | +1.9 |
| ui_dump_serve | 2022.1 | 2020.5 | 1.00× | -0.1 |
| ui_find | 2039.9 | 1980.0 | 1.03× | -2.9 |
| ui_pass_tty | 2030.1 | 1991.3 | 1.02× | -1.9 |
exit: 0

## adb2a adb2b --max-drift 15
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| host_adb2_version | 1.9 | 2.0 | 0.96× | +4.2 |
| host_bash_true | 2.5 | 2.8 | 0.90× | +11.0 |
| host_true | 0.9 | 1.0 | 0.93× | +7.7 |
| ui_dump | 9.5 | 10.8 | 0.88× | +13.2 |
| ui_dump_cold | 1248.1 | 1233.8 | 1.01× | -1.1 |
| ui_dump_cold_direct | 1240.7 | 1228.2 | 1.01× | -1.0 |
| ui_dump_direct | 7.8 | 8.0 | 0.97× | +2.6 |
| ui_dump_first_call | 1258.4 | 1243.1 | 1.01× | -1.2 |
| ui_dump_fresh40 | 10.0 | 10.8 | 0.92× | +8.9 |
| ui_dump_serve | 3.2 | 3.3 | 0.96× | +3.8 |
| ui_find | 9.6 | 9.6 | 1.00× | -0.1 |
| ui_find_serve | 3.2 | 3.2 | 1.00× | +0.3 |
| ui_pass_tty | 9.6 | 9.4 | 1.02× | -1.9 |
exit: 0

## stock1 adb2a
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 1982.1 | 9.5 | 207.71× | -99.5 |
| ui_dump_cold | 1982.3 | 1248.1 | 1.59× | -37.0 |
| ui_dump_serve | 2022.1 | 3.2 | 637.97× | -99.8 |
| ui_find | 2039.9 | 9.6 | 212.80× | -99.5 |
| ui_pass_tty | 2030.1 | 9.6 | 211.29× | -99.5 |
| host_adb2_version | nan | 1.9 | n/a | n/a |
| host_bash_true | nan | 2.5 | n/a | n/a |
| host_true | nan | 0.9 | n/a | n/a |
| ui_dump_cold_direct | nan | 1240.7 | n/a | n/a |
| ui_dump_direct | nan | 7.8 | n/a | n/a |
| ui_dump_first_call | nan | 1258.4 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.0 | n/a | n/a |
| ui_find_serve | nan | 3.2 | n/a | n/a |
exit: 0

## stock1 adb2b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 1982.1 | 10.8 | 183.42× | -99.5 |
| ui_dump_cold | 1982.3 | 1233.8 | 1.61× | -37.8 |
| ui_dump_serve | 2022.1 | 3.3 | 614.87× | -99.8 |
| ui_find | 2039.9 | 9.6 | 212.95× | -99.5 |
| ui_pass_tty | 2030.1 | 9.4 | 215.30× | -99.5 |
| host_adb2_version | nan | 2.0 | n/a | n/a |
| host_bash_true | nan | 2.8 | n/a | n/a |
| host_true | nan | 1.0 | n/a | n/a |
| ui_dump_cold_direct | nan | 1228.2 | n/a | n/a |
| ui_dump_direct | nan | 8.0 | n/a | n/a |
| ui_dump_first_call | nan | 1243.1 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.8 | n/a | n/a |
| ui_find_serve | nan | 3.2 | n/a | n/a |
exit: 0

## stock2 adb2a
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2048.2 | 9.5 | 214.64× | -99.5 |
| ui_dump_cold | 2019.7 | 1248.1 | 1.62× | -38.2 |
| ui_dump_serve | 2020.5 | 3.2 | 637.46× | -99.8 |
| ui_find | 1980.0 | 9.6 | 206.54× | -99.5 |
| ui_pass_tty | 1991.3 | 9.6 | 207.26× | -99.5 |
| host_adb2_version | nan | 1.9 | n/a | n/a |
| host_bash_true | nan | 2.5 | n/a | n/a |
| host_true | nan | 0.9 | n/a | n/a |
| ui_dump_cold_direct | nan | 1240.7 | n/a | n/a |
| ui_dump_direct | nan | 7.8 | n/a | n/a |
| ui_dump_first_call | nan | 1258.4 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.0 | n/a | n/a |
| ui_find_serve | nan | 3.2 | n/a | n/a |
exit: 0

## stock2 adb2b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2048.2 | 10.8 | 189.54× | -99.5 |
| ui_dump_cold | 2019.7 | 1233.8 | 1.64× | -38.9 |
| ui_dump_serve | 2020.5 | 3.3 | 614.38× | -99.8 |
| ui_find | 1980.0 | 9.6 | 206.69× | -99.5 |
| ui_pass_tty | 1991.3 | 9.4 | 211.19× | -99.5 |
| host_adb2_version | nan | 2.0 | n/a | n/a |
| host_bash_true | nan | 2.8 | n/a | n/a |
| host_true | nan | 1.0 | n/a | n/a |
| ui_dump_cold_direct | nan | 1228.2 | n/a | n/a |
| ui_dump_direct | nan | 8.0 | n/a | n/a |
| ui_dump_first_call | nan | 1243.1 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.8 | n/a | n/a |
| ui_find_serve | nan | 3.2 | n/a | n/a |
exit: 0
