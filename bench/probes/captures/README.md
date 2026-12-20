Captures of stock adb 1.0.41 (platform-tools 37.0.0) talking to a stock server on an Android 17
emulator, recorded with `bench/probes/capture_stock.py` on 2026-12-20. `connN.c2s` is what the client
sent on its Nth connection, `connN.s2c` what the server answered. Cited by the codec tests.

- `a/` : `env -u TERM adb -s emulator-5572 shell 'echo out; echo err >&2; exit 7'`
  conn1 `host:version`, conn2 `host-serial:emulator-5572:features` (full feature list), conn3 `host:tport:serial:` + `shell,v2,raw:` + packets.
- `b/` : one command each, TERM=xterm-256color unless noted, in this order (3 connections each):
  conn1-3 `TERM=xterm adb -s emulator-5572 shell true`, conn4-6 `adb -s nope shell true` (FAIL),
  conn7-8 `adb -t 1 shell true` (`host-transport-id:1:features`, `host:transport-id:1`),
  conn9-10 `adb -d shell true` (FAIL), conn12-13 `adb -e shell true`, conn15-16 `adb shell true`.
  Some connN files are empty or contain only a features reply; see the codec tests for the exact ones they use.
