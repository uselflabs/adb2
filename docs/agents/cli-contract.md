# adb2 CLI contract for agents

Decided in ADR-0003, exit codes from PLAN §4. Every example below is real output of
`target/release/adb2` against the private server and emulator `emulator-5574` (2026-12-20), with
`duration_ms` as measured. Fixtures: `crates/adb2-cli/tests/json_mode.rs`.

## Modes

| | Plain mode | JSON mode |
|---|---|---|
| Enabled by | default | global `--json` before the subcommand, or `ADB2_JSON=<anything but empty or 0>` |
| stdout / stderr / exit status | identical to stock adb (the oracle) | one envelope on stdout (one line, `\n` terminated), stderr empty |
| Exit status | stock's | typed, table below |

`--json` is read only among the global options of stock's own option loop (`adb_commandline`,
`client/commandline.cpp:1569-1650` at android-17.0.0_r2): `server nodaemon fork-server -d -e -a
--exit-on-write-error` stand alone; `--reply-fd --one-device -L -s -t -H -P` take the next token (`-s
--json` names a serial called `--json`); `-H<host>`, `-P<port>`, `-s<digit..>`, `-t<digit..>` carry
their value attached. The first other token starts the command, and everything from there on goes to the
device and to stock untouched: `adb2 --json shell echo --json` runs `echo --json` on the device.
`--json` is removed from the argv given to stock and nothing else changes in it.

## Envelope (`schema` 1)

```
{"schema":1,"op":"shell","ok":false,"via":"native","serial":"emulator-5574","exit_code":7,
 "transport_id":1,"stdout":"out\n","stderr":"err\n","status":20,"duration_ms":10}
```

| Field | Meaning |
|---|---|
| `schema` | Always `1`. A breaking change bumps it. |
| `op` | `shell`, `exec-out`, `devices` for native ops; for a passthrough run the command word (`install`, `get-state`, ...). |
| `ok` | `true` exactly when `status` is 0: the operation completed and the command, if any, exited 0. |
| `via` | `"native"` (adb2 served it) or `"stock-adb"` (passthrough, stock output captured). Absent on refusals (nothing ran). |
| `serial` | The serial requested with `-s` / `ANDROID_SERIAL`; absent when the device was chosen another way. |
| `exit_code` | Exit status of the command that ran (device command, or stock). Present only when a command ran. |
| `error` | `{"kind", "message"}`. Present only when no command ran to completion. |
| `status` | adb2's own process exit code (table below). Always present, so a caller that lost the process status can still read it. |
| `duration_ms` | Wall time of the operation. |
| `stdout`, `stderr` | Command output. See the `_b64` rule. `exec-out` has `stdout` only (the service has no stderr and no exit code). |
| `transport_id` | `shell` only: the server's transport id, when it reports one. |
| `devices` | `devices` only: list of `{"serial","state","info"}`, parsed by `adb2_proto::smart::parse_devices` (from the right, so a state with spaces such as `no permissions (...); see [url]` is kept whole). `info` holds only what the line has: `usb` (device path), `product`, `model`, `device` (strings), `transport_id` (number). |
| `raw`, `raw_b64` | `devices` only: the server's reply text, or its base64 under `raw_b64` when it is not valid UTF-8 (same rule as `stdout`). |

**`_b64` rule.** `stdout` / `stderr` are JSON strings when the bytes are valid UTF-8. Otherwise the
text field is absent and `stdout_b64` / `stderr_b64` carries the standard base64 (RFC 4648, padded)
of the raw bytes. Any other adb2 interface that carries bytes is to follow the same rule. Output is held in
memory in JSON mode, so use plain `exec-out > file` for a large `screencap`.

Examples:

```
$ adb2 --json devices
{"schema":1,"op":"devices","ok":true,"via":"native","devices":[{"serial":"emulator-5568","state":"device","info":{}},{"serial":"emulator-5574","state":"device","info":{}}],"raw":"emulator-5568\tdevice\nemulator-5574\tdevice\n","status":0,"duration_ms":0}

$ adb2 --json -s emulator-5574 exec-out 'head -c 8 /dev/urandom'
{"schema":1,"op":"exec-out","ok":true,"via":"native","serial":"emulator-5574","stdout_b64":"IBUalbf6LAE=","status":0,"duration_ms":11}

$ adb2 --json shell true          # two devices, no -s
{"schema":1,"op":"shell","ok":false,"via":"native","error":{"kind":"multiple_devices","message":"more than one device/emulator"},"status":11,"duration_ms":0}

$ adb2 --json -s emulator-5574 get-state        # not native: stock ran, output captured
{"schema":1,"op":"get-state","ok":true,"via":"stock-adb","exit_code":0,"stdout":"device\n","stderr":"","status":0,"duration_ms":15}

$ adb2 --json -s emulator-5574 logcat
{"schema":1,"op":"logcat","ok":false,"error":{"kind":"usage","message":"'logcat' does not end on its own, so --json mode refuses it; run it without --json, or use a bounded form (docs/agents/cli-contract.md)"},"status":2,"duration_ms":0}
```

## Exit codes (JSON mode only)

| `status` | `error.kind` | When |
|---|---|---|
| 0 | none | `ok`: the command exited 0 |
| 2 | `usage` | A command `--json` refuses (below). Nothing ran. |
| 10 | `no_device`, `device_not_found` | `no devices/emulators found`, `no emulators found`, `no devices found`; `device '<s>' not found`, `no device with transport id '<n>'` (`transport.cpp:979-988`). |
| 11 | `multiple_devices` | `more than one device/emulator`, `... USB device`, `... emulator`, `... device with serial <s>` (`transport.cpp:1006-1032`). |
| 12 | `unauthorized` | `device unauthorized.` plus the adb key hint (`transport.cpp:1059`). |
| 13 | `offline` | `device offline`, `device still connecting`, `device still authorizing` (`transport.cpp:1049-1071`). |
| 14 | `server`, `protocol`, `stock_adb` | Host-side error: the server answered `FAIL` with an unrecognised message, the stream broke after the service request, or stock adb cannot be found or run (`$ADB2_STOCK_ADB`, recursion guard). Added 2026-12-20 (ADR-0003 §3). |
| 20 | none (`ok` false, `exit_code` set) | The command ran and exited non-zero. `exit_code` is the device's (native) or stock's (passthrough) status. A stock process killed by a signal reports 128 + signal. |
| 30 | `timeout` | Connecting to the server, or the server's reply to a setup request (`host:version`, `host:features`, `host:tport:`), took more than 5 s. |

Plain mode keeps stock's exit codes, never these. The `message` of a server `FAIL` is the server's
text verbatim (it may span lines, like the unauthorized hint).

Code 30 covers the setup bound only. There is no `--timeout` yet: it needs the `Deadline` threading of the resident-agent spike (PR #24, not merged), so it is left to a follow-up issue.
Once the service request is written, adb2 waits for the device command like stock does.

## Passthrough under `--json`

Anything adb2 does not serve natively, and any native op that stock must take over (server not
running, stale server version, a `shell` form adb2 declines), runs the stock adb with stdout and
stderr captured, stdin inherited, and the same environment, then reports it with `via: "stock-adb"`.
Stock exit 0 gives `status` 0. Any other stock exit gives `status` 20 with stock's code in
`exit_code`, deterministically, including stock's own usage errors. adb2 does not parse stock's text.
If stock autostarts a server, the run ends when stock does (verified: `--json devices` on a dead
private port returned in 34 ms with the `* daemon started successfully` banner in `stderr`).

## Refused under `--json` (status 2, `usage`)

Commands that do not end on their own cannot produce one envelope, so they are refused instead of
hanging: `shell` with no command (interactive); `logcat` without a bounding flag (`-d -t -g -c -S -L
-m`); `track-devices`, `track-app`, `jdwp`; `wait-for-*`; `server`, `nodaemon` or `fork-server` anywhere among the global options. Run
them without `--json`, or use a bounded form. Other long-running passthrough commands (a slow
`install`, `bugreport`) are not refused and are not time-limited yet.

## Registry

Native ops are `adb2_core::ops::Op` implementations (`NAMES`): a typed request and response per op,
with output streamed into the writers of `Io`. Plain mode renders the result as stock does; JSON
mode renders it as above. Both modes call the same `Op::run`.
