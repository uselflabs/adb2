# bench/showcase.json schema (version 1)

Written by `python3 -I bench/showcase.py` from `bench/results/` only. Deterministic (no timestamp), so rerunning is idempotent. A dashboard page renders this file as is.

- `schema_version`: 1. `window_s`: max seconds between paired runs (7200). `targets_source`: where targets come from (PLAN §2, tag E).
- `transports[]`: `{id: emulator|usb|other, label, stock_baseline_dir, caveats[]}`.
- `classes[]`: one per PLAN §2 class (A..H, A', B', E'): `id, title, plan_baseline_ms, target{text, tag:"E"}, ratio_e, x100, ceiling, rows[]`.
- `rows[]` (class x workload x transport): `workload, title, transport, stock, adb2, ratio, ratio_text, pair, caveats[], missed, unpaired_adb2_dirs[]`.
  - `stock` / `adb2`: `null` or `{median_ms, mean_ms, stddev_ms, n, label:"M", dir, run_label, transport}`; `adb2` also has `passthrough`.
  - `ratio`: stock median / adb2 median, or `null`. `null` whenever there is no same-session pair or the run is passthrough.
  - `ratio_text`: `"6.1×"`, `"~1× (passthrough via stock adb)"` or `"not measured"`.
  - `pair`: `{stock_dir, adb2_dir, delta_s}` or `null`. `missed`: cause string from the adb2 run's MISSED.md, else `null`.
- `runs[]`, `excluded[]` (INVALID.md runs with reason), `compat[]` (diff-* PASS/FAIL counts).
