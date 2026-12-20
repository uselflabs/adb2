# Provisional USB baseline (stock adb only)

- Device: Samsung SM-S928B (Android 17), serial R5CX90W6V6W, private server port 5146.
- **Link is USB 2.0: 480 Mb/s** (`system_profiler SPUSBHostDataType`, Link Speed). Bulk rows (push 100 MiB 2815 ms ≈ 36 MiB/s,
  pull 2547 ms ≈ 39 MiB/s) are bounded by USB 2.0, not by the phone. Re-run on a USB 3 cable/port before citing bulk numbers.
- Host was loaded: loadavg 9.54 at start, because two implementer/reviewer agents were building and testing concurrently.
  Treat every row as provisional until a second, quiet run agrees within 15% (`bench/compare.py --max-drift 15`).
- Verification: 14/14 PASS.
- Phase 1 sign-off (#6) re-runs stock beside adb2 in the same session; this run is only an early look at the USB floor.
