# beyond-adb probes (emulator, stock adb only)

- `trial.ndjson`: `bench/probes/beyond-adb/trial_probe.py <adb> <serial> 4 5`: LeziBook's trial recipe (shape of
  `app/tool/kokoro_bench_matrix.sh`) vs the same steps as one device-side script (`trial_device.sh`) in one `adb shell`.
  The "app" is a stand-in that logs the marker 5 s after launch. `detect_lag_ms` is host-side (± one adb call of skew).
  The `detect_ms` inside `device_json` is not used (the device clock read gave one negative value).
- `agent_loop_stock.ndjson`: `agent_loop_stock.py`: open Settings, tap "Network & internet", verify "Airplane mode" is
  off, check the crash buffer; the stock way (uiautomator dump + cat + host regex + input tap + dumpsys window).
- `temp_read.json`: hyperfine of three ways to read the temperature (the fourth, `adb abb battery get temp`, exits 1
  under stock `abb:` and aborted the run: see call-latency.md on `abb:` exit codes).
- `tokens.tsv`: bytes and bytes/4 of each stock answer and of the compact forms (`compact_ui.py`, `log_summary.py`).
  The large raw dumps are not committed (README.txt).
- Host load1 was 5.0-5.4 for the timed parts (load.txt) and higher earlier: wall times are indicative; process counts,
  bytes and the trial overhead difference (≈1 s vs ≈0.1 s) are far outside that noise.
