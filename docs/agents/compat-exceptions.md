# Intended plain-mode differences from stock adb

ADR-0003 makes plain mode byte- and exit-identical to the installed stock adb. Each difference that
is intended is listed here with its evidence, so the differential suites can treat it as known
instead of as a regression. Nothing else may differ.

## 1. Closed stdin (`adb2 shell … <&-`): adb2 works, stock fails

- **Stock:** with fd 0 closed, the stock client's server socket lands on fd 0. It then misdetects
  the server ("daemon not running; starting now", "ADB server didn't ACK") and exits 1 without
  running the command.
- **adb2:** native shell opens its sockets normally, finds the server, runs `cat; echo done` and
  prints `done`, exit 0. adb2 does not replicate the stock bug.
- **Evidence:** compat audit of PR #22, case `i-closed`
  (`bench/results/compat-pr22/20261220-191533/emu/i-closed/`: `meta.stock` rc=1, `meta.adb2` rc=0,
  `out.adb2` = `done`).
- **Scope:** only the closed-fd-0 situation. Any case where fd 0 is open (a file, a pipe, a tty,
  `/dev/null`) is identical to stock.
