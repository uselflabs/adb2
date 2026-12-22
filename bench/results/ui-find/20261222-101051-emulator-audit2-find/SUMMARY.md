# PR #181 audit, emulator TCP
failed: none

## stock1 stock2 --max-drift 15
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_find | 2017.7 | 2014.2 | 1.00× | -0.2 |
exit: 0

## adb2a adb2b --max-drift 15
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| host_true | 1.0 | 1.0 | 0.92× | +8.5 |
| ui_dump_fresh40 | 10.3 | 10.4 | 1.00× | +0.5 |
| ui_find | 9.8 | 10.0 | 0.98× | +2.2 |
exit: 0

## stock1 adb2a
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_find | 2017.7 | 9.8 | 206.26× | -99.5 |
| host_true | nan | 1.0 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.3 | n/a | n/a |
exit: 0

## stock1 adb2b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_find | 2017.7 | 10.0 | 201.72× | -99.5 |
| host_true | nan | 1.0 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.4 | n/a | n/a |
exit: 0

## stock2 adb2a
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_find | 2014.2 | 9.8 | 205.89× | -99.5 |
| host_true | nan | 1.0 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.3 | n/a | n/a |
exit: 0

## stock2 adb2b
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| ui_find | 2014.2 | 10.0 | 201.36× | -99.5 |
| host_true | nan | 1.0 | n/a | n/a |
| ui_dump_fresh40 | nan | 10.4 | n/a | n/a |
exit: 0
