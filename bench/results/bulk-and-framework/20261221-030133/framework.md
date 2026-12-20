| case | route | median ms | min | mean ± sd | vs stock | vs shell,v2 |
|---|---|---:|---:|---:|---:|---:|
| pm list packages | stock adb shell | 45.49 | 31.61 | 54.08 ± 27.57 | 1.00× | 0.45× |
| pm list packages | shell,v2 (resident client) | 25.09 | 21.57 | 30.52 ± 11.3 | 1.81× | 0.81× |
| pm list packages | shell,v2:cmd <svc> (skips the sh wrapper script) | 20.27 | 11.74 | 28.95 ± 20.74 | 2.24× | 1.00× |
| pm list packages | abb_exec | 8.13 | 3.43 | 9.93 ± 6.53 | 5.60× | 2.49× |
| pm list packages | abb | 10.0 | 4.88 | 10.53 ± 5.0 | 4.55× | 2.03× |
| pm path (error: unknown pkg) | stock adb shell | 47.27 | 36.39 | 50.78 ± 13.07 | 1.00× | 0.47× |
| pm path (error: unknown pkg) | shell,v2 (resident client) | 26.91 | 11.56 | 29.13 ± 17.13 | 1.76× | 0.82× |
| pm path (error: unknown pkg) | shell,v2:cmd <svc> (skips the sh wrapper script) | 22.19 | 12.84 | 23.28 ± 10.13 | 2.13× | 1.00× |
| pm path (error: unknown pkg) | abb_exec | 3.53 | 1.66 | 7.81 ± 9.48 | 13.39× | 6.29× |
| pm path (error: unknown pkg) | abb | 5.91 | 1.71 | 7.71 ± 4.75 | 8.00× | 3.75× |
| settings get | stock adb shell | 54.81 | 39.08 | 58.13 ± 14.42 | 1.00× | 0.32× |
| settings get | shell,v2 (resident client) | 24.44 | 13.87 | 26.71 ± 8.35 | 2.24× | 0.72× |
| settings get | shell,v2:cmd <svc> (skips the sh wrapper script) | 17.64 | 8.87 | 21.62 ± 14.24 | 3.11× | 1.00× |
| settings get | abb_exec | 2.88 | 2.04 | 4.86 ± 3.92 | 19.03× | 6.12× |
| settings get | abb | 3.93 | 1.97 | 5.9 ± 5.55 | 13.95× | 4.49× |
| settings get (error: bad ns) | stock adb shell | 40.76 | 27.35 | 44.24 ± 11.38 | 1.00× | 0.44× |
| settings get (error: bad ns) | shell,v2 (resident client) | 25.68 | 11.69 | 26.75 ± 8.69 | 1.59× | 0.70× |
| settings get (error: bad ns) | shell,v2:cmd <svc> (skips the sh wrapper script) | 17.86 | 8.02 | 19.42 ± 10.36 | 2.28× | 1.00× |
| settings get (error: bad ns) | abb | 4.59 | 2.03 | 6.47 ± 5.79 | 8.88× | 3.89× |
| settings put | stock adb shell | 50.54 | 26.82 | 48.9 ± 12.81 | 1.00× | 0.45× |
| settings put | shell,v2 (resident client) | 23.06 | 12.95 | 24.99 ± 11.07 | 2.19× | 0.98× |
| settings put | shell,v2:cmd <svc> (skips the sh wrapper script) | 22.6 | 7.63 | 25.33 ± 10.95 | 2.24× | 1.00× |
| settings put | abb_exec | 4.43 | 1.82 | 7.87 ± 6.2 | 11.41× | 5.10× |
| settings put | abb | 4.1 | 2.19 | 8.18 ± 8.13 | 12.33× | 5.51× |
| pm grant | stock adb shell | 60.71 | 26.95 | 66.99 ± 28.01 | 1.00× | 0.45× |
| pm grant | shell,v2 (resident client) | 28.03 | 10.77 | 33.39 ± 19.44 | 2.17× | 0.97× |
| pm grant | shell,v2:cmd <svc> (skips the sh wrapper script) | 27.11 | 8.41 | 45.55 ± 48.33 | 2.24× | 1.00× |
| pm grant | abb_exec | 4.63 | 2.31 | 14.17 ± 19.0 | 13.11× | 5.86× |
| pm grant | abb | 4.33 | 2.8 | 10.71 ± 12.01 | 14.02× | 6.26× |
| am start (cold, after force-stop) | stock adb shell | 97.5 | 58.46 | 145.86 ± 135.86 | 1.00× | 0.46× |
| am start (cold, after force-stop) | shell,v2 (resident client) | 65.47 | 34.79 | 76.82 ± 33.71 | 1.49× | 0.68× |
| am start (cold, after force-stop) | shell,v2:cmd <svc> (skips the sh wrapper script) | 44.65 | 25.59 | 51.04 ± 21.55 | 2.18× | 1.00× |
| am start (cold, after force-stop) | abb_exec | 16.58 | 6.09 | 18.48 ± 9.15 | 5.88× | 2.69× |
| am start (cold, after force-stop) | abb | 26.63 | 5.33 | 40.47 ± 33.05 | 3.66× | 1.68× |
| input keyevent HOME (leaves Settings) | stock adb shell | 92.34 | 60.19 | 108.23 ± 50.43 | 1.00× | 0.31× |
| input keyevent HOME (leaves Settings) | shell,v2 (resident client) | 40.89 | 23.56 | 67.05 ± 50.41 | 2.26× | 0.70× |
| input keyevent HOME (leaves Settings) | shell,v2:cmd <svc> (skips the sh wrapper script) | 28.44 | 14.12 | 35.08 ± 23.62 | 3.25× | 1.00× |
| input keyevent HOME (leaves Settings) | abb_exec | 20.59 | 2.75 | 29.43 ± 35.54 | 4.48× | 1.38× |
| input keyevent HOME (leaves Settings) | abb | 12.87 | 2.88 | 16.94 ± 15.04 | 7.17× | 2.21× |
| input tap (no-op at 1,1) | stock adb shell | 83.73 | 47.64 | 109.48 ± 81.62 | 1.00× | 0.76× |
| input tap (no-op at 1,1) | shell,v2 (resident client) | 52.23 | 38.63 | 73.03 ± 72.03 | 1.60× | 1.22× |
| input tap (no-op at 1,1) | shell,v2:cmd <svc> (skips the sh wrapper script) | 63.56 | 21.19 | 73.91 ± 39.57 | 1.32× | 1.00× |
| input tap (no-op at 1,1) | abb_exec | 13.77 | 3.89 | 29.45 ± 37.42 | 6.08× | 4.62× |
| input tap (no-op at 1,1) | abb | 26.34 | 3.04 | 52.34 ± 62.99 | 3.18× | 2.41× |
| input tap (lands on Settings row) | stock adb shell | 42.5 | 30.19 | 51.29 ± 24.96 | 1.00× | 0.42× |
| input tap (lands on Settings row) | shell,v2 (resident client) | 21.89 | 14.37 | 27.98 ± 15.17 | 1.94× | 0.82× |
| input tap (lands on Settings row) | shell,v2:cmd <svc> (skips the sh wrapper script) | 17.97 | 13.35 | 24.18 ± 20.72 | 2.37× | 1.00× |
| input tap (lands on Settings row) | abb_exec | 6.24 | 4.0 | 9.84 ± 9.78 | 6.81× | 2.88× |
| input tap (lands on Settings row) | abb | 9.62 | 4.75 | 19.83 ± 28.78 | 4.42× | 1.87× |
| wm size | stock adb shell | 53.49 | 33.8 | 64.35 ± 36.45 | 1.00× | 0.36× |
| wm size | shell,v2 (resident client) | 26.96 | 17.34 | 30.7 ± 15.99 | 1.98× | 0.72× |
| wm size | shell,v2:cmd <svc> (skips the sh wrapper script) | 19.35 | 9.88 | 20.83 ± 10.94 | 2.76× | 1.00× |
| wm size | abb_exec | 4.05 | 2.17 | 6.35 ± 6.05 | 13.21× | 4.78× |
| wm size | abb | 4.24 | 2.23 | 6.4 ± 5.46 | 12.62× | 4.56× |
| dumpsys battery | stock adb shell | 38.52 | 32.73 | 42.22 ± 10.57 | 1.00× | 0.42× |
| dumpsys battery | shell,v2 (resident client) | 16.14 | 10.66 | 22.3 ± 18.71 | 2.39× | 1.00× |
| dumpsys battery | exec: | 18.82 | 12.83 | 20.58 ± 8.17 | 2.05× | 0.86× |
verify: 67 / 69 ok
