# Cold `ui dump`, main's helper jar against the PR's (#169)

Old 0e99b2d88af19585250463dedc56fec4abfa519a (jar 21420 bytes), new 5c0d26b8ef4feb47cbe54b32309d7ea82c5fcf24 (jar 37079 bytes).
Rules and gates: the header of `bench/probes/ui-helper/jarcost_audit.py`, written before the data.

## emulator (emulator TCP)

Stock control (`exec-out uiautomator dump /dev/tty`): block medians 1965, 1942, 1954, 1975 ms, drift 1.7% (limit 15%), overall median 1960.7 ms.

Rounds kept 96, discarded for load 0, dropped otherwise 0.

Gates: all pass

| case | metric | n | old median ms | new median ms | HL new-old ms | 90% interval | median diff | quartiles of diff | sd of diff | says |
|---|---|---:|---:|---:|---:|---|---:|---|---:|---|
| present | total | 48 | 1197.7 | 1198.1 | -0.56 | [-4.91, +3.78] | -2.07 | -10.03 .. +9.86 | 24.3 | PASS |
| present | warm | 48 | 10.6 | 10.7 | +0.14 | [-0.07, +0.34] | -0.03 | -0.33 .. +0.72 | 1.5 | decides nothing |
| present | start | 48 | 168.1 | 169.3 | -0.75 | [-3.34, +1.91] | -0.31 | -5.88 .. +5.00 | 22.8 | decides nothing |
| present | tail | 48 | 1026.8 | 1027.1 | +0.58 | [-1.39, +2.73] | +0.79 | -4.07 .. +5.34 | 9.8 | decides nothing |
| missing | total | 48 | 1241.0 | 1243.0 | +2.83 | [-2.14, +8.31] | +2.87 | -8.64 .. +12.93 | 66.4 | PASS |
| missing | warm | 48 | 10.6 | 10.8 | +0.10 | [-0.05, +0.28] | +0.14 | -0.41 .. +0.38 | 0.9 | decides nothing |
| missing | start | 48 | 212.2 | 212.6 | +2.18 | [-1.67, +7.07] | +1.54 | -7.00 .. +13.43 | 45.2 | decides nothing |
| missing | tail | 48 | 1026.6 | 1027.5 | +0.37 | [-1.92, +2.42] | +1.31 | -5.62 .. +4.98 | 23.8 | decides nothing |

**emulator, cold, jar present: PASS: -0.6 ms, 90% [-4.9, +3.8], upper end below +20 ms**
**emulator, cold, jar missing: PASS: +2.8 ms, 90% [-2.1, +8.3], upper end below +20 ms**

**Result: rule met on the devices run**
