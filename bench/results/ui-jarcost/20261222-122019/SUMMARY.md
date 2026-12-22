# Cold `ui dump`, old jar against new jar (#169)

Rules, threshold and metrics: the header of `bench/probes/ui-helper/jarcost_audit.py`, written before the data.
Rule agreed on #169 before any timed data: jar present decides at 20 ms on every device; jar missing blocks at 100 ms.

## emulator (emulator TCP)

Stock control (`exec-out uiautomator dump /dev/tty`): block medians 2060, 2066, 2084, 2086 ms, drift 1.3% (limit 15%), overall median 2075.2 ms.

Rounds kept 48, discarded for load 2, dropped otherwise 0.

- missing: load: load1 8.5 at the end of the round
- missing: load: load1 9.0 at the end of the round

| case | metric | n | old median ms | new median ms | HL new-old ms | 90% interval | median diff | quartiles of diff | sd of diff | says |
|---|---|---:|---:|---:|---:|---|---:|---|---:|---|
| present | total | 24 | 1329.9 | 1327.1 | -1.1 | [-8.9, +7.4] | -3.1 | -14.0 .. +13.6 | 44.3 | NO REGRESSION |
| present | start | 24 | 181.5 | 186.1 | +2.9 | [-0.9, +6.8] | +2.5 | -4.6 .. +10.6 | 34.1 | NO REGRESSION |
| present | tail | 24 | 1147.9 | 1142.2 | -4.4 | [-12.2, +3.9] | -4.6 | -23.6 .. +12.1 | 21.2 | not judged |
| present | warm | 24 | 14.7 | 14.0 | -0.2 | [-1.8, +1.0] | -0.1 | -2.7 .. +1.9 | 5.0 | not judged |
| missing | total | 24 | 1369.5 | 1373.8 | +4.0 | [-8.2, +14.0] | +2.6 | -19.6 .. +25.9 | 33.2 | NO REGRESSION |
| missing | start | 24 | 223.5 | 227.4 | +3.1 | [-2.5, +8.7] | +2.5 | -5.3 .. +10.9 | 30.0 | NO REGRESSION |
| missing | tail | 24 | 1145.9 | 1147.3 | +1.5 | [-6.8, +9.4] | +4.9 | -13.8 .. +15.5 | 27.9 | not judged |
| missing | warm | 24 | 13.1 | 16.0 | +2.2 | [+1.2, +3.5] | +2.2 | +0.9 .. +4.8 | 3.6 | not judged |

**emulator, jar present: NO REGRESSION at 20 ms (by total: -1.1 ms, 90% [-8.9, +7.4])**
**emulator, jar missing: NO REGRESSION at 100 ms (by total: +4.0 ms, 90% [-8.2, +14.0]); for information NO REGRESSION at 20 ms (by total: +4.0 ms, 90% [-8.2, +14.0])**

## phone (USB 2.0)

Stock control (`exec-out uiautomator dump /dev/tty`): block medians 3125, 3126, 3074, 3111 ms, drift 1.7% (limit 15%), overall median 3114.2 ms.

Rounds kept 48, discarded for load 0, dropped otherwise 0.

| case | metric | n | old median ms | new median ms | HL new-old ms | 90% interval | median diff | quartiles of diff | sd of diff | says |
|---|---|---:|---:|---:|---:|---|---:|---|---:|---|
| present | total | 24 | 2582.6 | 2580.7 | -3.3 | [-21.5, +24.7] | -3.9 | -34.6 .. +33.0 | 71.7 | INCONCLUSIVE |
| present | start | 24 | 1294.4 | 1298.6 | +11.1 | [-5.1, +37.1] | +5.6 | -13.8 .. +47.8 | 61.9 | INCONCLUSIVE |
| present | tail | 24 | 1302.6 | 1291.3 | -11.5 | [-22.6, +1.0] | -13.3 | -30.1 .. +11.8 | 37.3 | not judged |
| present | warm | 24 | 42.0 | 46.3 | +4.7 | [+3.1, +6.7] | +4.7 | +2.0 .. +6.7 | 6.8 | not judged |
| missing | total | 24 | 2869.0 | 2900.0 | +36.6 | [+4.4, +60.4] | +30.9 | -0.5 .. +91.9 | 78.8 | REGRESSES |
| missing | start | 24 | 1577.8 | 1603.5 | +31.3 | [+13.0, +55.1] | +29.3 | +2.8 .. +88.3 | 56.3 | REGRESSES |
| missing | tail | 24 | 1294.4 | 1292.9 | +0.6 | [-15.9, +16.1] | +0.8 | -30.5 .. +32.5 | 44.8 | not judged |
| missing | warm | 24 | 41.3 | 47.8 | +5.4 | [+2.7, +7.8] | +5.6 | +0.0 .. +10.3 | 6.7 | not judged |

**phone, jar present: INCONCLUSIVE at 20 ms (by start: +11.1 ms, 90% [-5.1, +37.1])**
**phone, jar missing: NO REGRESSION at 100 ms (by total: +36.6 ms, 90% [+4.4, +60.4]), measurably slower but below the threshold; for information REGRESSES at 20 ms (by total: +36.6 ms, 90% [+4.4, +60.4])**

**Claim "cold `ui dump` does not regress": NOT SHOWN: a cell is inconclusive or invalid**
