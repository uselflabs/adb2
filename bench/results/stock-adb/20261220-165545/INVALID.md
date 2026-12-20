# INVALID as a baseline (cause not isolated)

This run was about 2× slower than the reruns at 20261220-170157 and -170357, with 5–15× higher stddev
(`shell true` 44.0 → 20.7 ms mean). That includes the **host-only** `adb version` (22.1 → 13.4 ms median),
so the device alone cannot explain it.

Two candidate causes, both present while this run executed, never isolated:
1. Emulator post-boot activity: the run started seconds after `sys.boot_completed=1`.
2. Host load: `brew install` + `cargo install cargo-nextest` (compiling) were running in the background.

Kept only as evidence. Do not compare against it.
Guards added: `bench/run.sh` refuses to run while rustc is active; the adb-bench skill requires a settled
device and two stock runs agreeing within 15% (`bench/compare.py --max-drift 15`).
