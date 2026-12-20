Compat audit of PR #30 (plain mode vs stock adb, plus a JSON-mode sweep), copied from the auditor's
result dir. Plain mode: 464/482 SAME, 18 explained DIFFs; JSON sweep: 73/73 valid envelopes.
Six outputs larger than 500 kB (the 3 MiB fixtures) were left out of this copy; their hashes
matched in the original run. Paths inside are temporary-directory paths of that run.

Trimmed for the repository: per-case artifacts (`adb2/`, `control/`) are kept only for the cases that
are not SAME in `results-merged.tsv`, and `json/` keeps `summary.tsv` only (the full 73-case JSON sweep
outputs and every SAME case's files are in the original run directory, not committed). The harness is in `h/`.
