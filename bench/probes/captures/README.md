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

Recorded on 2026-12-20 with `capture_stock.py` listening on 5151 in front of the private server on 5141; the
emulators on that server were `emulator-5568` (another session's) and `emulator-5574`. Each directory is one
stock command, conn1 is always `host:version` (reply `OKAY00040029`):
- `c/` : `adb devices` (conn2 `host:devices`).
- `d/` : `adb devices -l` (conn2 `host:devices-l`, long listing with product/model/device/transport_id).
- `e/` : `adb -s emulator-5574 exec-out echo 'a b' "c'd"` (conn2 `host:tport:serial:emulator-5574` + `exec:echo 'a b' 'c'\''d'`).
- `f/` : `adb -s nosuch exec-out true` (conn2 `host:tport:serial:nosuch`, FAIL `device 'nosuch' not found`; stock then
  printed `error: device 'nosuch' not found` and exited 255).
- `g/` : `adb exec-out true` with two devices (conn2 `host:tport:any`, FAIL `more than one device/emulator`; exit 255).
