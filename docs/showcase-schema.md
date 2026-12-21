# bench/showcase.json schema (version 2)

Written by `python3 -I bench/showcase.py` from `bench/results/` only. Deterministic (no timestamp), so rerunning is idempotent and `--check` detects stale output (it covers verify.log, `.na` files and NOTES.md, which are embedded in `runs[]`). A dashboard page renders this file as is. Principle: unknown means no ratio.

- `schema_version`: 2. `window_s`: extra time bound between paired runs (7200). `load_max`: loadavg above this is a caveat. `targets_source`: PLAN §2, tag E.
- `transports[]`: `{id: emulator|usb|other, label, stock_baseline_dir, caveats[]}`.
- `classes[]`: one per PLAN §2 class: `id, title, plan_baseline_ms, target{text, tag:"E"}, ratio_e, x100, ceiling, rows[]`.
- `rows[]` (class x workload x transport):
  - `stock`, `adb2`: `null` or `{median_ms, mean_ms, stddev_ms, n, label:"M", dir, run_label, transport}`; `adb2` also has `passthrough` and `via`. `stock` is the paired run when a pair exists, else the transport baseline. `stock_range` (bimodal workloads) is `{min_ms, max_ms, dirs}`. `session_stock` (non-bimodal, paired rows) is `{min_ms, max_ms, dirs}` over every valid same-session stock run; `stock_drift_pct` is its `max/min - 1` in percent (`null` with one stock run).
  - `ratio_range_text` (`"1.07–1.16"`, or `null`): `ratio_range` formatted once by `showcase.py` (two decimals, from the unrounded ratios, one number if both ends print the same). The README and the site print this string, so they cannot round differently.
  - `ratio` (stock median / adb2 median), `ratio_range` (bimodal workloads, and any workload with two or more valid same-session stock runs: `[stock_min/adb2, stock_max/adb2]`; `ratio` is then its low end, the conservative one), `ratio_kind` (`native` | `passthrough`), `ratio_text` (`"6.1×"`, `"0.98× (passthrough via stock adb)"`, `"no ratio (path unknown)"`, `"1.07–1.16×"`, `"no ratio (stock drift 20.0%)"` (same-session stock runs disagree by more than 15%, so the baseline is not settled; adb2 and stock medians are still listed), `"n/a (reason)"`, `"not measured"`). Ratios are `null` unless proven.
  - `pair`: `{stock_dir, adb2_dir, delta_s}`. Pair proof: equal `session:` and `boot_id:`, adb2 `stock-sha256` equals stock `bin-sha256`, same serial, `transport:` and `usb-link:`, same hyperfine command after normalising the binary path, dates within `window_s`.
  - `na[]`: `{dir, reason}` (`.na` file, verify.log FAIL or missing PASS, hyperfine exit_code != 0, no verify.log for an adb2 run).
  - `missed` (cause from MISSED.md), `target_missed` (`{target_ms, cause}`; cause `"not recorded"` when the adb2 median is above a numeric PLAN target and nothing explains it), `caveats[]`, `unpaired_adb2_dirs[]`, `superseded_adb2_dirs[]`.
- `runs[]`: every accepted run with `session, boot_id, date, caveats, notes (NOTES.md text), verify_log_sha256, na, via, workloads`.
- `excluded[]`: INVALID.md runs and runs whose label disagrees with binary identity, with `reason`. `compat[]`: diff-* `PASS/FAIL/INVALID/SKIP` counts.

Per-run files written by `bench/run.sh`: `env.txt` (`session`, `boot_id`, `bin-sha256`, `stock-sha256`, `transport`, `usb-link`), `<workload>.via` (`native`, `stock-adb`, `stock`, `unknown`).
