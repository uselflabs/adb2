# ui-find bench (emulator, emulator TCP)

drift gate (stock1 vs stock2, 15%):
```
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2030.7 | 2024.5 | 1.00× | -0.3 |
| ui_dump_cold | 2026.5 | 2027.4 | 1.00× | +0.0 |
| ui_dump_serve | 1994.8 | 1998.6 | 1.00× | +0.2 |
| ui_find | 2029.4 | 2032.7 | 1.00× | +0.2 |
| ui_pass_tty | 2005.0 | 2013.5 | 1.00× | +0.4 |
exit: 0
```

Labels: stock `ui_dump_serve` is adb2's own shell-v2 recipe inside one serve session (the in-session comparator), not stock adb; `ui_dump_cold` means no helper process, the jar already pushed; `ui_dump`, `ui_find`, `ui_pass_tty` run through a bash wrapper on both arms, `*_direct` are adb2 alone (stock's recipe is two processes, so it has no direct arm).

adb2 against stock1 (compare.py, same names):
```
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2030.7 | 9.7 | 209.87× | -99.5 |
| ui_dump_cold | 2026.5 | 1238.9 | 1.64× | -38.9 |
| ui_dump_serve | 1994.8 | 3.2 | 616.89× | -99.8 |
| ui_find | 2029.4 | 9.5 | 214.64× | -99.5 |
| ui_pass_tty | 2005.0 | 9.5 | 212.10× | -99.5 |
| ui_dump_direct | nan | 7.7 | n/a | n/a |
| ui_find_direct | nan | 7.8 | n/a | n/a |
| ui_find_serve | nan | 3.1 | n/a | n/a |
```
adb2 against stock2:
```
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 2024.5 | 9.7 | 209.23× | -99.5 |
| ui_dump_cold | 2027.4 | 1238.9 | 1.64× | -38.9 |
| ui_dump_serve | 1998.6 | 3.2 | 618.05× | -99.8 |
| ui_find | 2032.7 | 9.5 | 214.98× | -99.5 |
| ui_pass_tty | 2013.5 | 9.5 | 212.99× | -99.5 |
| ui_dump_direct | nan | 7.7 | n/a | n/a |
| ui_find_direct | nan | 7.8 | n/a | n/a |
| ui_find_serve | nan | 3.1 | n/a | n/a |
```
