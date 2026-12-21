# ui-find bench (a04, USB (usb:2-1))

drift gate (stock1 vs stock2, 15%):
```
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 3154.1 | 3178.9 | 0.99× | +0.8 |
| ui_dump_cold | 3133.0 | 3164.8 | 0.99× | +1.0 |
| ui_dump_serve | 3182.6 | 3169.5 | 1.00× | -0.4 |
| ui_find | 3174.5 | 3133.9 | 1.01× | -1.3 |
| ui_pass_tty | 3161.5 | 3132.8 | 1.01× | -0.9 |
exit: 0
```

Labels: stock `ui_dump_serve` is adb2's own shell-v2 recipe inside one serve session (the in-session comparator), not stock adb; `ui_dump_cold` means no helper process, the jar already pushed; `ui_dump`, `ui_find`, `ui_pass_tty` run through a bash wrapper on both arms, `*_direct` are adb2 alone (stock's recipe is two processes, so it has no direct arm).

adb2 against stock1 (compare.py, same names):
```
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 3154.1 | 36.2 | 87.10× | -98.9 |
| ui_dump_cold | 3133.0 | 2511.4 | 1.25× | -19.8 |
| ui_dump_serve | 3182.6 | 18.0 | 176.71× | -99.4 |
| ui_find | 3174.5 | 31.5 | 100.82× | -99.0 |
| ui_pass_tty | 3161.5 | 30.2 | 104.51× | -99.0 |
| ui_dump_direct | nan | 30.8 | n/a | n/a |
| ui_find_direct | nan | 29.5 | n/a | n/a |
| ui_find_serve | nan | 16.7 | n/a | n/a |
```
adb2 against stock2:
```
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_dump | 3178.9 | 36.2 | 87.78× | -98.9 |
| ui_dump_cold | 3164.8 | 2511.4 | 1.26× | -20.6 |
| ui_dump_serve | 3169.5 | 18.0 | 175.98× | -99.4 |
| ui_find | 3133.9 | 31.5 | 99.53× | -99.0 |
| ui_pass_tty | 3132.8 | 30.2 | 103.56× | -99.0 |
| ui_dump_direct | nan | 30.8 | n/a | n/a |
| ui_find_direct | nan | 29.5 | n/a | n/a |
| ui_find_serve | nan | 16.7 | n/a | n/a |
```
