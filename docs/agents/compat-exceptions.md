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
- **Under the name `adb` (argv[0]=adb):** the flag still works, only `ADB2_TIMEOUT_MS` is ignored. Stock says
  `adb: unknown command --timeout`; `adb --timeout 700 -s $S shell "sleep 20"` through an `adb` symlink prints
  `adb2: timed out after 700 ms` and exits 124 after 0.73 s (`bench/results/compat-audit-phase1/20261221-024218/special/an-flag-timeout-named-adb`,
  `meta` rc=124; `bench/results/compat-audit-phase1/20261221-024218/special/an-env-ignored` shows `ADB2_TIMEOUT_MS=1` ignored, rc 0).
- **Also differs, with the flag or with `ADB2_TIMEOUT_MS` set** (both make a stock run a child instead of an `exec`):
  a stock that dies of a core-dumping signal makes adb2 exit 128 + n instead of dying of that signal.
  `ADB2_TIMEOUT_MS` itself is ignored for interactive and unbounded plans (exact list in `cli-contract.md`).

## 3. `adb2 help --json` and `--via` (adb2-only)

- **Stock:** `adb help --json` prints the usage text (it ignores arguments); `adb --via stock shell true` prints `adb: unknown command --via`.
- **adb2:** `help --json` (the argument exactly `--json`, or `--json help` / `ADB2_JSON=1` with plain `help`) prints the route table as one JSON envelope; `--via <v>` among the global options is adb2's and is removed before stock sees the arguments.
- **Scope:** only those spellings. Plain `adb2 help` (and `help` with any other argument) is stock's, byte for byte, and `ADB2_JSON` is ignored under the name `adb`. Without `--via`, routing is unchanged (`bench/diff.sh`, PR for #33).
- **Evidence:** `crates/adb2-cli/tests/route.rs`.
- **`--via native` failure text:** when native device selection fails, adb2 does not hand the command to
  stock and prints its own stderr, exit 1. `--via native -s nosuch shell true`:
  `adb2: --via native: the native path failed before anything ran: device 'nosuch' not found; not handed to stock`
  (stock: `adb: device 'nosuch' not found`); with two devices and no `-s`: `...: more than one device/emulator; not handed to stock`
  (stock: `adb: more than one device/emulator`). stdout is empty and rc is 1 in both, only stderr differs.
  Evidence: `bench/results/compat-audit-phase1/20261221-024218/special/via-native-nodev` and `via-native-multi` (`err.adb2` / `err.stock`; `special/results.tsv`
  marks them `SAME+DIFF-stderr rc=1/1`; they come from `special.sh`, not the 481-case matrix, whose 4 intended diffs are the `p-json-*` cases of section 4).

## 4. `adb2 --json <cmd>` in plain position (adb2-only)

- **Stock:** `adb --json -s S shell true` and `adb -s S --json shell echo hi` print `adb: unknown command --json`, exit 1, empty stdout.
- **adb2:** `--json` among the global options (or `ADB2_JSON=1`, which is ignored only under the name `adb`/`adb.exe`) makes the command print one JSON
  envelope (ADR-0003 section 2, `cli-contract.md` "Modes"), exit status per PLAN section 4 (`shell 'exit 7'` gives status 20, not 7).
  Under the name `adb`, `--json` is still honoured and `ADB2_JSON` is ignored.
- **Scope:** `--json` before the subcommand only. `--json` after the subcommand (`adb2 shell --json ...`) is an argument of
  that subcommand and equals stock (case `p-json-after`, SAME).
- **Evidence:** `bench/results/compat-audit-phase1/20261221-024218/results-merged.tsv` cases `p-json-pre-shell-true`, `p-json-pre-shell-echo`, `p-json-pre-shell-exit`,
  `p-json-after-sub` (DIFF stdout/stderr/rc, files under `adb2/common/<case>/`, e.g. `p-json-after-sub/err.stock` =
  `adb: unknown command --json`, `out.adb2` = the envelope). Under the name `adb`: `special/an-json-flag` (envelope printed)
  and `special/an-json-env-ignored` (`ADB2_JSON=1` gives plain `ok`).

## 5. `adb2 --adb2-version` (adb2-only)

- **Stock:** `adb --adb2-version` prints `adb: unknown command --adb2-version`, exit 1.
- **adb2:** `--adb2-version` as the command, after any global options and optionally followed by `--json`, prints `adb2 <version> (<git>)` and exits 0 without contacting a server
  (works on a dead port); with `--json` (before or after) or `ADB2_JSON=1` it prints one JSON envelope.
- **Scope:** not answered under the name `adb`, after the subcommand (`shell --adb2-version` goes to stock, which rejects it: `adb shell: illegal option -- -`), or with an
  extra argument (goes to stock); `version` and `--version` are stock's, byte for byte.
- **Evidence:** `bench/results/compat-audit-phase1/20261221-024218/special/`: `av-plain` (`adb2 0.1.0-alpha (959353d)`), `av-json`, `av-json-pre`, `av-env-json`,
  `av-no-server-needed` (rc 0 on a dead port), `av-named-adb` (`err.adb2` = `err.stock` = `adb: unknown command --adb2-version`),
  `av-after-subcmd`, `av-version`, `av-dashdash-version` (SAME as stock); `av-extra-arg` (rc 1, no stock run).

## 6. `adb2 info` and `adb2 settings get|put` (adb2-only)

- **Stock:** `adb info` and `adb settings ...` print `adb: unknown command info` / `settings`, exit 1. Under the name `adb`, adb2 hands them to stock unchanged.
- **adb2:** the commands of [cli-contract.md](cli-contract.md) "`info` and `settings get|put`". Plain-mode output is adb2's own format (nothing stock prints to compare with); the
  JSON envelope is the contract's. Differential check against the stock recipe: `--via native` and `--via stock` give the same envelope once `via`, `fallback_reason`,
  `transport_id`, `duration_ms` (and for `info` the volatile `uptime_s`, `data_free_kb`) are dropped, and a value `put` stored reads back byte-identical through plain `adb shell settings get`.

## 7. `adb2 wait boot|log|gone|activity|cool` and `adb2 ready` (adb2-only)

- **Stock:** `adb wait` prints `adb: unknown command wait` and `adb ready` prints `adb: unknown command ready`, exit 1 (stock has `wait-for-<transport>-<state>`, which has no boot or log form). Under the name `adb`, adb2 hands `wait` and `ready` to stock unchanged.
- **adb2:** read-only waits that end on a device condition and say how long that took (`waited_ms`, `polls`). `wait boot` ends when `getprop sys.boot_completed` reads `1`. `wait log <regex> [--tag T]` ends on the first line logged after the call that matches (logcat's ECMAScript regex): older lines never match. Plain mode prints the log line (nothing for boot) and exits 0, 124 on `--timeout` (GNU `timeout`), 1 on any other failure, 2 on usage. Default timeouts when neither `--timeout` nor `ADB2_TIMEOUT_MS` is given: 180 s (boot), 60 s (log) [E].
- **`ready`, `wait gone <pkg>`, `wait activity <A>`, `wait cool [--max-temp C]`** (#35 PR 2) are read-only like the two above: `ready [--boot] [--min-free-mb N] [--unlocked]` ends when booted, the package manager answers and `/data` has enough free (it reports the keyguard and never dismisses it), `wait gone` when `pidof` finds no process, `wait activity` when the resumed activity matches, `wait cool` when the battery is at most `--max-temp` (default 35.0 C [E]). Fields, defaults and statuses: [cli-contract.md](cli-contract.md) "`ready`, `wait gone`, `wait activity`, `wait cool`".
- **Global options go before `wait`.** `wait boot --timeout 5` is a usage error that says so.
- **Lines of the `adbd` tag never match, and `--tag adbd` is a usage error** (untagged waits pass `adbd:S` to logcat): every poll is itself a service request that adbd logs, so a regex such as `printf`, `logcat` or `service requested` ended a stock-route wait on the poll's own log line [M, emulator].
- **The regex is never on a device command line.** adbd logs every service string at I level, so a regex whose text was on the command line matched adbd's own log line and ended the wait at once [M, emulator and Samsung A04]. adb2 passes it as `printf '\x..'` escapes, so `adb2 wait log` works with a regex that matches its own command, which a hand-written `adb shell logcat -e RE -m 1` does not.
- Differential check: `--via native` and `--via stock` give the same envelope once `via`, `fallback_reason`, `transport_id`, `duration_ms`, `waited_ms`, `polls` are dropped, and the same `line`.

## 8. `ADB2_INSTALL_INCREMENTAL=1`: `install` (opt-in, off by default)

Without the setting `install` is stock's. With it, plain `adb install` may differ in these ways, also under the name `adb` ([cli-contract.md](cli-contract.md) "`ADB2_INSTALL_INCREMENTAL`"):

- **stderr:** one more line when adb2 did not add or verify an `.idsig`, or left one out: `adb2: no .idsig added or verified: <reason>` or `adb2: left out the .idsig beside the APK: it does not match it`.
- **A replaced APK argument** (signature found only in Gradle's folder, or a mismatched one beside the APK): stock's messages name a path under the temporary directory; adb2 stays as stock's parent, so a stock killed by a core-dump signal shows as exit 128 + n.
- **A signature from Gradle's folder:** stock installs incrementally where it would have streamed, with its own different stdout; Play Protect skips its pre-install scan on that route.
- **A mismatched `.idsig` beside the APK:** stock gets the APK without it, where stock alone would have tried to use it.
- **`--timeout`** (adb2-only): up to a quarter of what is left goes to adb2's own check before stock starts.
