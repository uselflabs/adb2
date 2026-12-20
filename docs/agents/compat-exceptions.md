# Intended plain-mode differences from stock adb

ADR-0003 makes plain mode byte- and exit-identical to the installed stock adb. Each difference that
is intended is listed here with its evidence, so the differential suites can treat it as known
instead of as a regression. Nothing else may differ.

## 1. Closed stdin (`adb2 shell|exec-out|devices … <&-`): adb2 works, stock fails

- **Stock:** with fd 0 closed, the stock client's server socket lands on fd 0. It then misdetects
  the server ("daemon not running; starting now", "ADB server didn't ACK") and exits 1 without
  running the command.
- **adb2:** native shell opens its sockets normally, finds the server, runs `cat; echo done` and
  prints `done`, exit 0. adb2 does not replicate the stock bug.
- **Evidence:** compat audit of PR #22, case `i-closed`
  (`bench/results/compat-pr22/20261220-191533/emu/i-closed/`: `meta.stock` rc=1, `meta.adb2` rc=0,
  `out.adb2` = `done`).
- **Also `exec-out` and `devices [-l]`** (same stock bug, same cause: the server socket lands on fd 0).
  Evidence: `bench/results/compat-closed-stdin/20261220-203737/`: with `<&-`, stock `exec-out echo hi`
  rc=255, `devices` and `devices -l` rc=1, all with the "daemon not running; starting now" /
  "ADB server didn't ACK" stderr and empty stdout; adb2 rc=0 with the normal output (`hi\n`, the device list).
- **Scope:** only the closed-fd-0 situation. Any case where fd 0 is open (a file, a pipe, a tty,
  `/dev/null`) is identical to stock.

## 2. `--timeout <ms>` (adb2-only option): `timed out` and exit 124

- **Stock:** has no such option: `adb --timeout 5 shell true` prints `adb: unknown command --timeout` and exits 1 (run on the private server, 2026-12-21).
- **adb2:** accepts `--timeout <ms>` / `--timeout=<ms>` (and `ADB2_TIMEOUT_MS`, not under the name
  `adb`) among the global options in plain mode too, bounds the whole run, and when it runs out prints
  `adb2: timed out after <ms> ms` on stderr and exits 124 (GNU `timeout`'s code). With the flag, a
  command that goes to stock runs it as a child instead of `exec` (same argv, environment, stdio and
  exit status; a fatal signal is re-raised). A bad value exits 2 with one stderr line.
- **Scope:** only when the user passes the flag (or sets the variable). Without it nothing changes:
  `bench/diff.sh` 36/36 PASS (`bench/results/diff-adb2-t31/20261221-001415-15649`). With the flag and no
  timeout reached, output and exit status equal stock's: the same 36 cases through a wrapper that runs
  `adb2 --timeout 60000 "$@"`, 36/36 PASS (`bench/results/diff-adb2-t31-with-timeout/20261221-001400-14359`).
- **Evidence:** `crates/adb2-cli/tests/timeout.rs`, `crates/adb2-core/tests/stream_deadline.rs`.
- **Also differs, with the flag or with `ADB2_TIMEOUT_MS` set** (both make a stock run a child instead of an `exec`):
  a stock that dies of a core-dumping signal makes adb2 exit 128 + n instead of dying of that signal.
  `ADB2_TIMEOUT_MS` itself is ignored for interactive and unbounded plans (exact list in `cli-contract.md`).

## 3. `adb2 help --json` and `--via` (adb2-only)

- **Stock:** `adb help --json` prints the usage text (it ignores arguments); `adb --via stock shell true` prints `adb: unknown command --via`.
- **adb2:** `help --json` (the argument exactly `--json`, or `--json help` / `ADB2_JSON=1` with plain `help`) prints the route table as one JSON envelope; `--via <v>` among the global options is adb2's and is removed before stock sees the arguments.
- **Scope:** only those spellings. Plain `adb2 help` (and `help` with any other argument) is stock's, byte for byte, and `ADB2_JSON` is ignored under the name `adb`. Without `--via`, routing is unchanged (`bench/diff.sh`, PR for #33).
- **Evidence:** `crates/adb2-cli/tests/route.rs`.
