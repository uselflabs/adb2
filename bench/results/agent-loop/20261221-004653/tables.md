
## settings flow

Runs: stock adb: 12 valid, 0 invalid, adb2 CLI (drop-in): 12 valid, 0 invalid, adb2 serve (cold session): 12 valid, 0 invalid, adb2 serve (warm session): 12 valid, 0 invalid

Per-step median ms (min-max over runs). Routes: who served the step.

| step | stock adb | adb2 CLI (drop-in) | adb2 serve (cold session) | adb2 serve (warm session) | routes (stock / cli / serve / warm) |
|---|---|---|---|---|---|
| devices | 16.5 (14-24) | 8.6 (5-20) | 5.0 (4-15) | 0.2 (0-2) | stock / native / serve-cache / serve-cache |
| info (10 reads) | 233.9 (211-394) | 205.2 (114-320) | 89.0 (61-219) | 87.7 (43-128) | stock / native / agent+shell-v2 / agent+shell-v2 |
| launch Settings | 635.0 (327-1007) | 585.6 (352-671) | 560.6 (305-926) | 551.9 (297-720) | stock / native / agent+shell-v2 / agent+shell-v2 |
| screenshot #1 | 380.0 (314-456) | 367.5 (306-566) | 354.2 (303-532) | 334.8 (266-461) | stock / native / agent / agent |
| UI dump + find node | 2417.1 (2064-2652) | 2393.6 (2204-2584) | 2343.1 (2035-2612) | 2336.2 (2119-2713) | stock / native / agent / agent |
| tap node | 27.9 (26-32) | 19.1 (18-24) | 12.9 (9-17) | 15.4 (11-20) | stock / native / agent / agent |
| wait next screen | 549.0 (531-579) | 519.6 (491-563) | 500.3 (476-523) | 489.5 (470-784) | stock / native / shell-v2 / shell-v2 |
| screenshot #2 | 402.4 (329-509) | 467.4 (371-609) | 358.1 (292-460) | 372.3 (261-523) | stock / native / agent / agent |
| return home | 112.3 (74-338) | 89.3 (53-384) | 126.4 (51-376) | 110.4 (66-342) | stock / native / agent+shell-v2 / agent+shell-v2 |

Totals: sum of the timed steps (includes device-bound work and poll sleeps)

| variant | total ms, median [min-max, IQR] | vs stock (paired per round) | processes per run | processes excluding polls | adb calls per run |
|---|---|---|---|---|---|
| stock adb | 4791.9 [4150.6-5202.5, IQR 4657.5-4855.8] | 1.00x (1.00-1.00) | 25 (24-26) | 18 | 25 |
| adb2 CLI (drop-in) | 4734.6 [4405.8-4956.7, IQR 4639.8-4896.9] | 1.00x (0.87-1.19) | 25 (24-26) | 18 | 25 |
| adb2 serve (cold session) | 4537.2 [4129.7-5025.6, IQR 4219.6-4678.2] | 0.96x (0.85-1.06) | 1 (1-1) | 1 | 22 |
| adb2 serve (warm session) | 4258.7 [4020.0-5095.7, IQR 4167.1-4450.4] | 0.92x (0.78-1.01) | 0 (0-0) | 0 | 21 |

Poll calls (a poll is one adb call or request; the count depends on device speed)

| variant | polls per run (median) | per-poll-call ms (median of all calls) |
|---|---|---|
| stock adb | 7 | 49.5 |
| adb2 CLI (drop-in) | 7 | 43.1 |
| adb2 serve (cold session) | 8 | 34.9 |
| adb2 serve (warm session) | 7 | 33.7 |

## trial flow

Runs: stock adb: 8 valid, 0 invalid, adb2 CLI (drop-in): 8 valid, 0 invalid, adb2 serve (cold session): 8 valid, 0 invalid, adb2 serve (warm session): 8 valid, 0 invalid

Per-step median ms (min-max over runs). Routes: who served the step.

| step | stock adb | adb2 CLI (drop-in) | adb2 serve (cold session) | adb2 serve (warm session) | routes (stock / cli / serve / warm) |
|---|---|---|---|---|---|
| devices | 17.7 (15-33) | 7.6 (5-10) | 5.8 (4-10) | 0.2 (0-0) | stock / native / serve-cache / serve-cache |
| before: battery + thermal | 128.4 (74-222) | 60.0 (50-182) | 113.6 (86-205) | 60.4 (33-122) | stock / native / agent / agent |
| push config | 41.4 (28-61) | 42.9 (25-69) | 15.5 (9-38) | 21.7 (14-27) | stock / stock-adb / shell-v2(b64 push emulation) / shell-v2(b64 push emulation) |
| force-stop | 80.4 (55-97) | 68.2 (34-81) | 53.3 (26-74) | 49.5 (16-78) | stock / native / agent / agent |
| logcat -c | 134.4 (115-155) | 139.7 (122-189) | 110.0 (103-123) | 119.3 (102-188) | stock / stock-adb / shell-v2 / shell-v2 |
| am start | 69.6 (54-121) | 63.5 (43-142) | 34.5 (20-96) | 80.8 (30-142) | stock / native / agent / agent |
| input keyevent | 599.8 (385-1103) | 587.2 (65-1182) | 335.8 (26-868) | 764.3 (55-952) | stock / native / agent / agent |
| wait for marker (app-bound) | 48.5 (28-118) | 58.3 (41-664) | 290.3 (35-555) | 36.7 (16-519) | stock / stock-adb / shell-v2 / shell-v2 |
| logcat -d -s TAG | 39.5 (27-57) | 55.6 (39-118) | 27.0 (17-96) | 23.0 (8-235) | stock / stock-adb / shell-v2 / shell-v2 |
| write result file (stand-in for the app) | 43.3 (30-93) | 29.4 (16-49) | 30.2 (12-102) | 20.3 (10-60) | stock / native / shell-v2 / shell-v2 |
| pull result file | 28.5 (20-46) | 32.7 (26-74) | 5.5 (1-19) | 3.7 (1-18) | stock / stock-adb / agent / agent |
| after: battery + thermal | 74.1 (56-129) | 58.6 (36-119) | 46.7 (26-58) | 45.9 (14-92) | stock / native / agent / agent |

Totals: sum of the timed steps (includes device-bound work and poll sleeps)

| variant | total ms, median [min-max, IQR] | vs stock (paired per round) | processes per run | processes excluding polls | adb calls per run |
|---|---|---|---|---|---|
| stock adb | 1327.9 [1226.7-1917.7, IQR 1259.1-1486.3] | 1.00x (1.00-1.00) | 14 (14-14) | 13 | 14 |
| adb2 CLI (drop-in) | 1421.2 [1181.7-1771.6, IQR 1236.1-1539.8] | 1.01x (0.64-1.44) | 14 (14-16) | 13 | 14 |
| adb2 serve (cold session) | 1144.5 [1032.7-1316.7, IQR 1061.6-1217.8] | 0.80x (0.60-1.01) | 1 (1-1) | 1 | 15 |
| adb2 serve (warm session) | 1280.6 [1045.1-1552.2, IQR 1140.8-1368.5] | 0.87x (0.78-1.16) | 0 (0-0) | 0 | 14 |

Poll calls (a poll is one adb call or request; the count depends on device speed)

| variant | polls per run (median) | per-poll-call ms (median of all calls) |
|---|---|---|
| stock adb | 1 | 48.4 |
| adb2 CLI (drop-in) | 1 | 58.3 |
| adb2 serve (cold session) | 2 | 38.4 |
| adb2 serve (warm session) | 1 | 31.9 |

Adb overhead per trial = total minus the app-bound window (`input keyevent`, which blocks while the app launches, plus the wait for the marker)

| variant | overhead ms, median [min-max, IQR] | vs stock (paired per round) | app-bound window ms (median) | app Displayed ms (median) |
|---|---|---|---|---|
| stock adb | 669.8 [541.7-877.3, IQR 628.5-703.3] | 1.00x (1.00-1.00) | 645.5 | 448 |
| adb2 CLI (drop-in) | 607.1 [512.9-822.3, IQR 537.4-645.7] | 0.92x (0.79-1.03) | 763.3 | 502 |
| adb2 serve (cold session) | 466.6 [414.1-548.3, IQR 449.0-514.3] | 0.71x (0.47-1.01) | 617.3 | 436 |
| adb2 serve (warm session) | 439.8 [338.1-785.2, IQR 404.3-477.9] | 0.70x (0.42-1.04) | 803.5 | 460 |

