---
name: adb-bench
description: Benchmark protocol for adb2 performance claims. Use before stating any speedup, when comparing adb2 to stock adb, or when a change may affect latency or throughput.
---

A speedup exists only as a saved run compared against the stock-adb baseline on the same device and transport.

## Steps

1. **Get a device on a private server port.** Follow the `device-lab` skill. Done when `ANDROID_ADB_SERVER_PORT=<port> adb devices` lists your serial as `device`. The port is never 5037.
2. **Quiet host, settled device.** Wait at least 5 minutes after `sys.boot_completed=1`. Nothing else may run on the device, and no builds may run on the host. `bench/run.sh` aborts while rustc is running, but other builds (brew, other implementers' worktrees) are on you to stop.
   A run made right after boot during a background cargo install came out 2× slow, host-only commands included (`bench/results/stock-adb/20261220-165545/INVALID.md`).
3. **Build release.** Run `cargo build --release -p adb2-cli`. Benchmarks use release builds only.
4. **Run the standard set for both binaries in the same session.** Device thermals and emulator load drift between sessions, so a candidate run is only valid against a baseline taken alongside it:
   ```
   ADB_BENCH_SERIAL=<serial> ADB_BENCH_PORT=<port> bench/run.sh
   ADB_BENCH_SERIAL=<serial> ADB_BENCH_PORT=<port> ADB_BIN=target/release/adb2 LABEL=adb2 bench/run.sh
   ```
   Each workload is verified once before timing: output compared with stock adb, or hashes checked on the device. A workload that fails verification becomes `<name>.na` and is never timed. Report it as "n/a". `BENCH_VERIFY_ONLY=1` runs just the checks.
5. **Add targeted cases.** For a new fast path, add a `verify <name> <check> && bench <name> …` pair to `bench/run.sh` (the check must prove the output is right, never just exit 0), or add a probe that verifies its bytes against stock adb to `bench/probes/`, so it is repeatable. A one-off timing in chat counts for nothing.
6. **Report.** Give a table per workload: stock median, adb2 median, ratio, floor (from `docs/PLAN.md` §1), and the paths of both result dirs. Done when every claimed ratio cites two result dirs.

## Rules
- A stock run is valid only if a second stock run in the same session agrees within 15% on every median: `python3 -I bench/compare.py <stock1> <stock2> --max-drift 15` exits 0. Otherwise the device is not settled: wait and rerun. Report a known-bimodal workload (uidump) as a range. `bench/showcase.py` applies a related but different gate, not this one: per workload, with `max/min - 1` over all valid same-session stock runs (order-independent), where `compare.py` checks the whole run, as `(stock2 - stock1) / stock1`, which depends on the order of the two dirs. A workload over 15% shows "no ratio (stock drift X%)"; otherwise its ratio is a range against every valid stock run, never only the nearest one. The two can disagree on the same dirs, so validate a new baseline with `compare.py` as above.
- Get ratios from `python3 -I bench/compare.py <stock> <adb2>`, never by hand.
- Compare medians. Treat a stddev above 25% of the mean as noise: rerun with more runs before claiming anything.
- Name the transport (emulator TCP, USB 2, USB 3, wifi) next to every number.
- Report work avoided (hash-skip, cache hit) as "skipped N bytes", separate from throughput.
- When a target in PLAN §2 is missed, record the measured ceiling and its cause (profile with `samply record`). A missed target with evidence is a valid result.
- Fixtures live in gitignored `bench/fixtures/`. `bench/run.sh` regenerates them.
