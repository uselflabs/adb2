# Cold `ui dump`, main's helper jar against the PR's (#169)

Old 0e99b2d88af19585250463dedc56fec4abfa519a (jar 21420 bytes), new 5c0d26b8ef4feb47cbe54b32309d7ea82c5fcf24 (jar 37079 bytes).
Rules and gates: the header of `bench/probes/ui-helper/jarcost_audit.py`, written before the data.

## phone (USB 2.0)

Stock control (`exec-out uiautomator dump /dev/tty`): block medians 3058, 3224, 3133, 3295 ms, drift 7.7% (limit 15%), overall median 3228.5 ms.

Rounds kept 48, discarded for load 1, dropped otherwise 0.

- present: load: load1 8.0 at the end of the round

Gates: all pass

| case | metric | n | old median ms | new median ms | HL new-old ms | 90% interval | median diff | quartiles of diff | sd of diff | says |
|---|---|---:|---:|---:|---:|---|---:|---|---:|---|
| present | total | 24 | 2722.4 | 2705.5 | +8.10 | [-30.78, +44.73] | +12.87 | -50.63 .. +94.76 | 123.1 | ACCEPTED |
| present | warm | 24 | 33.4 | 34.2 | +0.84 | [-0.69, +2.19] | +0.92 | -1.64 .. +2.72 | 4.1 | decides nothing |
| present | start | 24 | 1489.5 | 1470.2 | -7.61 | [-45.87, +28.98] | -1.98 | -95.93 .. +89.84 | 102.3 | decides nothing |
| present | tail | 24 | 1230.4 | 1232.2 | +5.29 | [-6.24, +23.46] | +3.97 | -11.94 .. +31.50 | 92.1 | decides nothing |
| missing | total | 24 | 3052.0 | 3113.0 | +26.46 | [-28.17, +76.26] | +15.70 | -44.16 .. +121.45 | 167.0 | ACCEPTED |
| missing | warm | 24 | 33.3 | 32.2 | -0.52 | [-1.95, +0.77] | -0.41 | -2.16 .. +1.44 | 4.8 | decides nothing |
| missing | start | 24 | 1848.1 | 1907.5 | +26.07 | [-23.22, +76.58] | +25.14 | -62.18 .. +123.34 | 149.8 | decides nothing |
| missing | tail | 24 | 1237.1 | 1232.3 | -3.16 | [-20.92, +15.70] | -1.80 | -31.46 .. +27.34 | 52.0 | decides nothing |

**phone, cold, jar present: ACCEPTED: +8.1 ms, 90% [-30.8, +44.7]; a slowdown of 20 ms is not excluded**
**phone, cold, jar missing: ACCEPTED: +26.5 ms, 90% [-28.2, +76.3]; a slowdown of 20 ms is not excluded**

**Result: rule met on the devices run; a slowdown of 20 ms is not excluded on phone/present, phone/missing**
