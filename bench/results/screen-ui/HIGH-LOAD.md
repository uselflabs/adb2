# All screen-ui runs so far were taken under high host load: indicative only

Host load1 was 13–70 on 10 cores (five or six emulators from parallel sessions, plus other load) during every run here.
That is outside the adb-bench rule (load1 < 5). Treat every timing as **indicative**. Under this load, stock
`uiautomator dump` took 10–30 s, where the settled baseline is ~2.1 s. Re-take the timings on a quiet host before they go
into a claim.

Load-independent results (correctness, not speed), which stand:
- `20261221-011500/equivalence-shot.tsv`: raw `screencap`, raw→host PNG (fast), device PNG (fast), device lz4 and device zstd-1
  all decode to **pixel-identical** RGBA against an adjacent stock `screencap -p` PNG, with the status bar frozen by SystemUI demo mode.
- `20261221-010320-dry/equivalence-ui.tsv`: the resident helper's dump (idle 0 and idle 1000) and a cold helper dump are
  **byte-identical** (`cmp`) to stock `uiautomator dump`.
- `20261221-010320-dry/coexist.txt`: while the helper holds the UiAutomation slot, stock `uiautomator dump` is **killed (rc=137)**.
  The cause is `UiAutomationManager.java:129` "already registered" at android-17.0.0_r2. After that, the helper still works.

`20261221-011500` was stopped by the coordinator (pause for host load) after the equivalence step, so it has no timings.

Update 2026-12-21 (resumed): the quiet-host runs `20261221-013830` (Settings), `20261221-014901` (home) and `20261221-015426`
(home, short) supersede these runs. Each of their A/B rounds started at load1 < 5.
