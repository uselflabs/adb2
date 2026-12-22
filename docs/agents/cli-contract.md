# adb2 CLI contract for agents

Decided in ADR-0003, exit codes from PLAN §4. Every example below is real output of
`target/release/adb2` against the private server and emulator `emulator-5574` (2026-12-20), with
`duration_ms` as measured. Fixtures: `crates/adb2-cli/tests/json_mode.rs`.

## Modes

| | Plain mode | JSON mode |
|---|---|---|
| Enabled by | default | global `--json` before the subcommand, or `ADB2_JSON=1` (exactly `1`; any other value is off) |
| Time bound | none (stock waits), unless adb2's own `--timeout <ms>` is passed: then exit 124 | none, unless `--timeout <ms>`: then `timeout`, status 30 (section below) |
| stdout / stderr / exit status | identical to stock adb (the oracle) | one envelope on stdout (one line, `\n` terminated), stderr empty |
| Exit status | stock's | typed, table below |

`--json` is read only among the global options of stock's own option loop (`adb_commandline`,
`client/commandline.cpp:1569-1650` at android-17.0.0_r2): `server nodaemon fork-server -d -e -a
--exit-on-write-error` stand alone; `--reply-fd --one-device -L -s -t -H -P` take the next token (`-s
--json` names a serial called `--json`); `-H<host>`, `-P<port>`, `-s<digit..>`, `-t<digit..>` carry
their value attached. The first other token starts the command, and everything from there on goes to the
device and to stock untouched: `adb2 --json shell echo --json` runs `echo --json` on the device.
`--json` is removed from the argv given to stock and nothing else changes in it. Option names are compared
as bytes, so a non-UTF-8 value (`-H\xff`) does not hide a later `--json`.

`ADB2_JSON` is ignored when adb2 runs under the name `adb` or `adb.exe` (it then stands in for stock
under Gradle, Flutter or an IDE and must keep stock's text); an explicit `--json` always works there
(ADR-0003, note of 2026-12-20). The rule keys on argv[0], so a shell shim named `adb` that execs adb2
under another name is not covered: install adb2 as `adb` with a symlink or hardlink, or have the shim
unset `ADB2_JSON`.

## `--adb2-version`

`adb2 [global options] --adb2-version [--json]` is answered by adb2 itself (never by stock): the command
line after the global options (same splitter as above: `-s x`, `--timeout <ms>`, `--json`, `ADB2_JSON=1`)
must be exactly `--adb2-version`, optionally followed by `--json`. Plain: one line, `adb2 <version> (<git describe>)`.
JSON: `{"schema":1,"op":"adb2-version","ok":true,"via":"adb2","status":0,"duration_ms":0,"adb2":{"version":"0.1.0-alpha","git":"v0.1.0-alpha","target":"x86_64-unknown-linux-musl"}}`
(field layout from `crates/adb2-cli/tests/version.rs`; the values are examples). `git` is `git describe --tags --always --dirty`
at build time (`ADB2_GIT_DESCRIBE` in release CI), or `unknown`. After the subcommand the flag belongs to the command
(`adb2 shell --adb2-version` is stock's, not adb2's: stock rejects it with `adb shell: illegal option -- -`; see
[compat-exceptions.md](compat-exceptions.md) §5, evidence `bench/results/compat-audit-phase1/20261221-024218/special/av-after-subcmd`).
Under the name `adb` it is not answered (stock-identical).
Stock's `--version` and `version` still go to stock, byte-identical in plain mode.

### Detecting adb2 (#100)

Under `--json`, `version` and `--version` are stock's passthrough envelope plus an `adb2` object next to stock's `stdout`:
`{"schema":1,"op":"version","ok":true,"via":"stock-adb","exit_code":0,"stdout":"Android Debug Bridge version 1.0.41\nVersion 37.0.0-14910828\n","stderr":"","adb2":{"version":"0.1.0-alpha","git":"v0.1.0-alpha","agents":["aarch64-linux-android"],"stock":{"path":"/usr/bin/adb","via":"path"}},"status":0,"duration_ms":12}`
(an example; values vary). The object is on **every** `version` / `--version` envelope: success, a non-zero stock exit, the
classified device errors, `timeout`, `output_limit`, `interrupted`, and the `stock_adb` error.
- `agents`: the target triples of the ABIs `serve` can deploy (`adb2_core::agent::SUPPORTED_ABIS`, mapped by `rust_triple_for_abi`; today arm64-v8a and x86_64) whose `adb2-agent-<triple>` regular file is in the agent folder (`$ADB2_AGENT_DIR`, else beside the binary), sorted; `[]` when there are none. Directories, `.bak` files and other names are not listed.
- `stock`: the stock adb that **ran**, taken from the run itself: `path` and `via`, the candidate that won (`env`, `path`, `android_home`, `android_sdk_root`, `default_sdk`). When no stock was started (not found, depth guard, cannot spawn) it is `{"path":null,"via":null,"error":"<why>"}` inside the usual `stock_adb` error envelope. On `timeout` and `interrupted` it names the adb that was started and then stopped.
- `adb2 help --json` carries only `adb2_version` (the semver string) beside `help_schema`.
- The `adb2-version` op (`--adb2-version --json`) has its own `adb2` object, `{version, git, target}`: it has no stock and no agent list. The two shapes share `version` and `git`.
Covered by `crates/adb2-cli/tests/version_json.rs` and `tests/version.rs`.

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
| `via` | `"native"` (adb2 served it), `"agent"` (`agent getprop`, answered by a resident on-device agent, or any `--via agent`) or `"stock-adb"` (passthrough, stock output captured). Absent on refusals (nothing ran). |
| `fallback_reason` | Why the fast path was not the one used: `"--via stock"` when forced on a command whose default is not stock; for `agent getprop` (default route: a resident daemon if one answers, else stock) the reason the recipe ran (no resident agent answered), or, with `--via agent`, why shell v2 answered instead of the agent. Absent otherwise. |
| `serial` | The serial requested with `-s` / `-s<digits>` / `ANDROID_SERIAL` (not when `-d`, `-e` or `-t` is given), on native and passthrough envelopes alike, and only on ops that select a device; absent when the device was chosen another way. Host-only ops never select a transport and carry no `serial` even when one was requested: `version`, `--version`, `help`, `--help`, `/?`, `devices`, `start-server`, `kill-server`, `connect`, `disconnect`, `pair`, `mdns`, `keygen`, `pubkey`, `host-features`, `server-status`, `inc-server`, `reconnect offline` and `forward --list` (only those forms: bare `reconnect`, `reconnect device`, the other `forward` forms and `reverse --list` select a device and keep `serial`), and a run with no command word at all (fixed in #144; `schema` stays 1). |
| `transport_id` | The id given with `-t`, or (`shell`) the one the server reported. With `-t` there is no `serial`: stock selects by transport id first (`adb_client.cpp:83-87`). |
| `exit_code` | Exit status of the command that ran (device command, or stock). Present only when a command ran. |
| `error` | `{"kind", "message"}`. Present when no command ran to completion, and when a failed passthrough run printed a device-selection error (then `exit_code` is stock's too). |
| `truncated` | `true` when output was cut: a stream reset mid-output (`protocol`), the cap (`output_limit`), or a `--timeout` that ran out (`timeout`, partial output kept). |
| `phase`, `idle_ms`, `bytes_received` | Only on a `timeout` caused by the idle limit (see `--idle-timeout`): `phase` is `"stream"`, `idle_ms` the limit that passed with nothing received and, for `shell`, no stdin written, `bytes_received` the payload bytes delivered before it went silent (`exec-out`: the stream's bytes; `shell`: decoded stdout plus stderr, no packet headers), so it equals the length of the partial output kept in `stdout` / `stderr`. |
| `status` | adb2's own process exit code (table below). Always present, so a caller that lost the process status can still read it. |
| `duration_ms` | Wall time of the operation. |
| `adb2` | `version` / `--version` only, also on their `stock_adb` error: `{version, git, agents, stock}` (see Detecting adb2). |
| `stdout`, `stderr` | Command output. See the `_b64` rule. `exec-out` has `stdout` only (the service has no stderr and no exit code). |
| `devices` | `devices` only: list of `{"serial","state","info"}`, parsed by `adb2_proto::smart::parse_devices` (the state is found from the closed set of `to_string(ConnectionState)`, `adb.cpp:144-173`, so a serial with spaces, `product:` / `model:` / `device:` values with spaces, and a state with spaces such as `no permissions (...); see [url]` is kept whole). In JSON mode `devices` always sends `host:devices-l` (one round trip, same as `devices -l`; `adb.cpp:1402-1412` at android-17.0.0_r2), with or without `-l`, so `info` carries what the server reports. `info` holds only what the line has: `usb` (the devpath word of the long form, usually `usb:...`; on macOS `usb:<locationId>X`, `usb_osx.cpp:235`, the bare serial only when there is no location id, `:296-297`; absent on Windows, `usb_windows.cpp:613`), `product`, `model`, `device` (strings), `transport_id` (number). |
| `raw`, `raw_b64` | `devices` only: the server's `host:devices-l` reply text (always the long form in JSON mode, whether or not `-l` was passed), or its base64 under `raw_b64` when it is not valid UTF-8 (same rule as `stdout`). |

**`_b64` rule.** `stdout` / `stderr` are JSON strings when the bytes are valid UTF-8. Otherwise the
text field is absent and `stdout_b64` / `stderr_b64` carries the standard base64 (RFC 4648, padded)
of the raw bytes. Any other adb2 interface that carries bytes is to follow the same rule. Output is held in
memory in JSON mode, so use plain `exec-out > file` for a large `screencap`.

Examples:

```
$ adb2 --json devices
{"schema":1,"op":"devices","ok":true,"via":"native","devices":[{"serial":"emulator-5578","state":"device","info":{"product":"sdk_gphone64_arm64","model":"sdk_gphone64_arm64","device":"emu64a","transport_id":1}}],"raw":"emulator-5578          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1\n","status":0,"duration_ms":1}

$ adb2 --json -s emulator-5574 exec-out 'head -c 8 /dev/urandom'
{"schema":1,"op":"exec-out","ok":true,"via":"native","serial":"emulator-5574","stdout_b64":"IBUalbf6LAE=","status":0,"duration_ms":11}

$ adb2 --json shell true          # two devices, no -s
{"schema":1,"op":"shell","ok":false,"via":"native","error":{"kind":"multiple_devices","message":"more than one device/emulator"},"status":11,"duration_ms":0}

$ adb2 --json -s emulator-5574 get-state        # not native: stock ran, output captured
{"schema":1,"op":"get-state","ok":true,"via":"stock-adb","exit_code":0,"stdout":"device\n","stderr":"","status":0,"duration_ms":15}

$ adb2 --json -s emulator-5574 logcat
{"schema":1,"op":"logcat","ok":false,"error":{"kind":"usage","message":"'logcat' is a logcat that follows the log; --json refuses it, with or without --timeout: run it without --json, or use a bounded form (docs/agents/cli-contract.md)"},"status":2,"duration_ms":0}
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
| 14 | `server`, `protocol`, `stock_adb`, `output_limit` | Host-side error: the server answered `FAIL` with an unrecognised message, the stream broke after the service request, or stock adb cannot be found or run (`$ADB2_STOCK_ADB`, recursion guard). `output_limit`: captured output went past the cap (below), a host-side limit; `truncated: true`, output not kept. Added 2026-12-20 (ADR-0003 §3). A `shell` stream that ends without an exit packet, and an `exec-out` stream that ends in a read error (reset), are `protocol`, 14, with the partial output kept and `truncated: true` for exec-out. A real device `exit 255` is still 20. Plain mode keeps stock's 255 / 0. |
| 20 | none (`ok` false, `exit_code` set) | The command ran and exited non-zero. `exit_code` is the device's (native) or stock's (passthrough) status. A stock process killed by a signal reports 128 + signal. The helpers `settings get` and `settings put` run several device commands, so their status-20 envelope has no `exit_code` (except when stock itself was killed by a signal: then `exit_code` is 128 + signal and there is no `errors` / `results` detail): `settings get` lists the failed keys in `errors` (`{key: exit code}`), `settings put` marks them `ok: false` in `results`. |
| 128+n | `interrupted` | adb2 got signal n (SIGINT 2, SIGTERM 15, SIGHUP 1) during a captured passthrough run or a helper's stock recipe (`info`, `settings`, `wait` on its stock route); the signal was forwarded to stock, which is waited for. Partial output and stock's `exit_code` are in the envelope. |
| 30 | `timeout` | `--timeout <ms>` ran out (below), or `--idle-timeout` / the JSON 60 s idle default ran out on an open stream (`phase: "stream"`, section below), or connecting to the server, or the server's reply to a setup request (`host:version`, `host:features`, `host:tport:`), took more than 5 s. |

Plain mode keeps stock's exit codes, never these. The `message` of a server `FAIL` is the server's
text verbatim (it may span lines, like the unauthorized hint).

Once the service request is written, adb2 waits for the device command like stock does, unless
`--timeout` is given.

## `--via` and `help --json` (ticket #33, ADR-0004)

`--via auto|native|agent|stock` is a global adb2 option, read among the global options like `--json` and `--timeout` and removed from the argv given to stock. Routes live in one table (`crates/adb2-cli/src/route.rs`); `adb2 help --json` prints it, and `--via auto` follows it, byte-identical to the behaviour before the option existed (`bench/diff.sh`, see the PR).

| `--via` | effect |
|---|---|
| `auto` | the table: native where adb2 serves it, else stock |
| `stock` | the stock recipe, no native attempt (no connection to the server from adb2); JSON `via: "stock-adb"` plus `fallback_reason: "--via stock"` when stock is not that command's default route (the field is absent otherwise) |
| `native` | native only. No native path (`install`, `shell` forms stock must handle, a server spec adb2 cannot use): usage, status 2, nothing runs. Native attempt fails before anything ran: plain exit 1 with `adb2: --via native: ...`; JSON `server`, status 14. Never stock. |
| `agent` | `serve`, `agent getprop`, `agent up|down|status` only; any other command is usage, status 2 |

A bad, missing or repeated value (`--via`, `--timeout`) is a usage error in both modes, checked before anything (even `help --json`) runs. `agent getprop` (adb2-only) defaults to a resident daemon when one answers (`via: "agent"`, no `fallback_reason`) and otherwise to its stock recipe with `fallback_reason` explaining it, and its `--json` envelope has one shape on every route (`op: "agent getprop"`, `values` object keyed by name, missing property = empty string as `getprop` prints it; in JSON mode the recipe puts a sentinel line after each value so multi-line values split exactly); `--via agent` always uses the agent. `serve`'s default per-request deadline comes from the explicit `--timeout` flag only, never from `ADB2_TIMEOUT_MS`. `serve` and `help` have no stock recipe, so `--via stock` on them is usage too. Envelope shape is unchanged: `via` is still `native` or `stock-adb`.

`adb2 help --json` (and `adb2 --json help`) returns an ordinary envelope (`op: "help"`, `via: "native"`) with `help_schema` (1, versions the `commands` layout), `global_options`, `commands` (one row per command, last row `*` = every other adb command: `name`, `summary`, `args`, `route`, `via`, `evidence` (`{emulator:[..],usb:[..]}`, absent for stock and `meta` rows), `exit` (statuses from the table above), `examples`, `stock`, `changes_device`) and `exit_codes`. The whole stdout is at most 13 KiB (a test asserts it; a smaller tiered index is planned in #173). It is the same document `serve` returns for `rpc.discover`.

## `--timeout <ms>` (ticket #31)

A global adb2 option, read among the global options like `--json` and removed from the argv given to
stock: `adb2 --timeout 5000 [--json] <cmd>` or `adb2 --timeout=5000 ...`. After the subcommand it is
the command's own argument. `ADB2_TIMEOUT_MS=<ms>` is the environment form (the flag wins; ignored
when adb2 runs as `adb` / `adb.exe`, like `ADB2_JSON`; empty = unset). The value is whole
milliseconds, 1 to 4294967295; a missing, non-numeric, zero or larger value is a usage error before
anything runs (JSON: `usage`, status 2; plain: `adb2: --timeout takes a whole number ...` on stderr,
exit 2). The flag is accepted in **both** modes: it is not a stock option, so passing it is the only way
to see the plain-mode behaviour below (`docs/agents/compat-exceptions.md` section 2).

It bounds the whole run from process start: connect and setup, native `shell` / `exec-out` / `devices`
streams, and a stock passthrough run. Each stage spends what is left, never a fresh allowance. The 5 s
setup cap still applies inside a longer budget: in plain mode a setup timeout with budget left goes to stock, which gets the
rest; in JSON mode it is final (`timeout`, status 30, message from the socket, not `timed out after`).

| | no `--timeout` | `--timeout` not reached | `--timeout` reached |
|---|---|---|---|
| plain, native | stock-identical | stock-identical | partial output already streamed; stderr `adb2: timed out after <ms> ms`; exit 124 |
| plain, passthrough | `exec` of stock | stock as a child: same argv, env, stdio, stdin, exit status (a fatal signal is re-raised); signals forwarded | stock stopped (SIGTERM, SIGKILL after 500 ms; Windows: `TerminateProcess`; the job object is created with SILENT_BREAKAWAY_OK, so a server that stock started detached is NOT killed); stderr line (a closed stderr is ignored); exit 124; a terminal stock left raw is restored |
| JSON, native | `ok` / typed errors | the usual envelope | `error.kind` `timeout`, `status` 30, `message` `timed out after <ms> ms`, partial `stdout` / `stderr` (`exec-out`: `stdout`), `truncated: true` |
| JSON, passthrough | captured | the usual envelope | same envelope, `via: "stock-adb"`, `message` ends `; stock adb was stopped`, whatever stock had written is kept |

`ADB2_TIMEOUT_MS` is ignored for plans a person sits in front of or that follow something with no end; the
explicit flag cuts any plan. Exactly:
- ignored for (plain mode only; under `--json` the variable always applies): a `shell` that stock gives a pty
  on a terminal, decided as stock's `adb_shell` does (`client/commandline.cpp:704-760`, android-17.0.0_r2):
  stdin is a terminal and there is no command (no `-t/-T/-x`, or `-t`), or `-t` / `-x` / `-tt` is given
  (`-x` and `-tt` force a pty, a single `-t` only needs a terminal, `-T` never, the last of `-t`/`-T`/`-x` wins,
  `-n` closes stdin first so `-nt top` finds no terminal and gets none); a following `logcat` (one `--json`
  refuses); `track-devices`, `track-app`, `track-jdwp`, `jdwp`, `mdns track-services`; `pair HOST` without a
  code; `backup`, `restore`, `raw`; `exec-out ''`; `server` / `nodaemon` / `fork-server`;
- applies to everything else, including `shell` with piped or redirected stdin (`echo cmds | adb2 shell`,
  it ends with its input), `shell <command>`, and `wait-for-*` (it ends when the device arrives; the wait
  an agent most needs bounded).
(Known gap, unverified: on Windows adb2 asks `IsTerminal`, which may count a mintty pipe as a terminal where stock's `_isatty` does not.)
A malformed `ADB2_TIMEOUT_MS` is a usage error (exit 2, JSON `usage`) only where it would apply; for an
ignored plan it is ignored too. A malformed `--timeout` is always an error.

Plain mode with the flag (or the variable) forwards INT, TERM, HUP, QUIT, USR1, USR2, ALRM, VTALRM, PROF,
XCPU and XFSZ, plus SIGEMT (macOS) and SIGIO, SIGPWR, SIGSTKFLT (Linux), to stock (Unix; SIGIO is left alone on
macOS, where it is discarded by default). If stock dies of a signal, adb2 dies of the same one, except for the
signals whose default action dumps core or raises a crash report (QUIT, ILL, TRAP, ABRT, FPE, BUS, SEGV,
SYS, XCPU, XFSZ, EMT): those are not re-raised (that would give a second crash report under adb2's name)
and adb2 exits 128 + n, a known deviation from `exec`. When a timeout stops a stock that had the terminal in
raw mode, adb2 restores the terminal settings it saw before the spawn, but only for a plan where stock raws the
terminal (an interactive `shell`, as above), only if adb2 is in the terminal's foreground process group
(a background job leaves the terminal alone), and only if the terminal is still exactly in the state
stock's `stdin_raw_init` leaves (`cfmakeraw`, VMIN 1, VTIME 0, `commandline.cpp:277-289`): a terminal that a
parent or another program changed is never touched. A stock that is stopped (Ctrl-Z, SIGSTOP, SIGTTOU, a
debugger) and continued does not disable the timeout.

Stock autostarting a server: the server survives only if the timeout lands after stock's ACK; a very short
timeout during startup makes the half-started server exit on its own (stock's behaviour; adb2 does not
kill it). Run `adb start-server` without a timeout, or give it a few seconds.

A timeout after the service request is final: the device command may still be running, and adb2
never hands the command to stock afterwards (the double-run rule). Commands that `--json` refuses
(`logcat` following, interactive `shell`, `track-devices`) are still refused with `--timeout`; they are `--json` refusals only: in plain mode `--timeout` is how to bound them (exit 124). A bare `wait-for-*` is not refused: it ends on its own once the device arrives, so with a limit (`--timeout`, or `ADB2_TIMEOUT_MS`) it runs as a captured stock command, and a limit that runs out is `error.kind` `timeout`, status 30, `via` `stock-adb`, stock stopped (SIGTERM, a kill 500 ms later; partial `stdout` and `stderr` kept, usually empty but stock's own lines such as `* daemon started successfully` when it started the server; `truncated` true). Without a limit `--json` refuses it (status 2; the message names `--timeout`). A command chained after it (`wait-for-device logcat`, `wait-for-device shell`: stock runs the rest of the line once the device is there, `client/commandline.cpp:1730-1746`, android-17.0.0_r2) is judged as that command: refused wherever it is refused alone, allowed (and bounded by the limit) where it is. A second `wait-for-*` word is stock's `unknown command` once the device is there, so with a limit it is allowed too and stock answers it. The wedged-device latch is [#47](https://github.com/uselflabs/adb2/issues/47); the `wait-for-*` half of [#48](https://github.com/uselflabs/adb2/issues/48) shipped with `ready` (#35 PR 2); `logcat` under `--json --timeout` is still #48.

## `--idle-timeout <s>` (#124)

A no-progress limit on an **open stream** (the native `exec-out` and `shell`), in whole seconds, `0` = off. It
is a global option like `--timeout` (before the command; `--idle-timeout=<s>` also works), removed from
the argv given to stock. A bad, missing or repeated value is a usage error (status 2) in both modes.
The timer restarts on every read, so a stream that keeps producing data is never cut, however long it
runs; it is independent of `--timeout` (the whole-run budget), and the earlier of the two ends the
stream. Setup waits (connect, `host:tport:`, the service OKAY) keep their own 5 s cap.

| | no flag | `--idle-timeout <s>` | `--idle-timeout 0` |
|---|---|---|---|
| plain mode | no limit, exactly stock (waits forever) | limit `<s>` | no limit |
| `--json` | limit **60 s** | limit `<s>` | no limit |

On expiry adb2 shuts the socket down (adbd then hangs up the device-side PTY child) and never hands the
command to stock: the command may be running, the same final rule as a `--timeout` after the service request.
- plain: partial output already written stays written, stderr gets `adb2: timed out: no data for <s> s`
  (`<n> ms` when not whole seconds), exit 124 (as `--timeout`).
- JSON: the `timeout` envelope, status 30, `message` `timed out: no data for <s> s`, with `phase: "stream"`,
  `idle_ms`, `bytes_received`, the partial `stdout` / `stderr` and `truncated: true`.

The timer counts progress in both directions: for `shell`, a successful write of stdin to the device re-arms it too, so
an upload through `cat > f` that prints nothing until stdin closes is not idle while stdin keeps flowing. Partial writes count (a device that reads stdin slowly is progressing). The host sees only the bytes its own kernel accepts, and how often that happens for a slow reader depends on the OS and the socket buffers (measured at a 20 KiB/s drain [M]: accepted every 5.0-5.1 s on macOS loopback, every 0.2 s on Linux 6.12 with a small receive buffer, `crates/adb2-core/tests/idle_slow_drain.rs`), so a limit shorter than that interval can still fire on a very slow reader. A write that
moves no bytes for the whole window (the device stopped reading) is no progress.

One rule for every route: an explicit `--idle-timeout <s>` with `s > 0` on a route that cannot enforce it is a usage error
(status 2), checked before anything runs and never silently dropped. That is every route except native `shell` and
`exec-out`: stock passthrough (`logcat`, `pull`, `install`, ...), `--via stock`, `devices`, `agent *` (including
`agent status`, `agent getprop`), `serve`. `--idle-timeout 0` is accepted everywhere. Use `--timeout <ms>` to bound those. With an explicit limit, **stock never runs** on native `shell` / `exec-out`, because it has no idle timer, so every decline
before the stream opens ends natively:
- a decline where stock would have served the command (server not running, stale server, no `shell_v2`, a protocol failure)
  is refused: status 2, `usage` under `--json` (no `via`, no `serial`, like the static refusal), message
  `--idle-timeout cannot be enforced: ...`;
- a device error (a `FAIL` from `host:features` / `host:tport:`: wrong serial, offline, still connecting) is that error: under `--json` its
  classified kind and status (`device_not_found` 10, `offline` 13, ...); in plain mode the line stock prints and its exit code: `shell` `adb: <message>`, 1 for a `FAIL` of the feature query
  (`error_exit`, `client/commandline.cpp:709`, `:1464-1471` at android-17.0.0_r2) and `error: <message>`, 1 for a later `FAIL` (`host:tport:`, `RemoteShell`, `client/commandline.cpp:649-651` (android-17.0.0_r2)); `exec-out` `error: <message>`, 255;
- a setup timeout (a stalled `host:features` / `host:tport:` reply, 5 s cap) is `timeout` (30) under `--json`; plain mode prints
  `adb2: timed out: ...` and exits 124, like a `--timeout` expiry.

Without an explicit flag (plain mode, or the JSON 60 s default) that hand-over stays as it was and stock runs it with no idle limit; the JSON envelope
says so in `fallback_reason`. Why this exists: a stalled adbd to server flow-control ack leaves a stream open and silent
forever ([docs/research/exec-out-stall/README.md](../research/exec-out-stall/README.md)), and "every wait has a timeout" is the agent contract.

## Passthrough under `--json`

Anything adb2 does not serve natively, and any native op that stock must take over (server not
running, stale server version, a `shell` form adb2 declines), runs the stock adb with stdout and
stderr captured, stdin inherited, and the same environment, then reports it with `via: "stock-adb"`.
Stock exit 0 gives `status` 0. Any other stock exit gives `status` 20 with stock's code in
`exit_code`, deterministically, including stock's own usage errors, with one refinement: when stock
failed and printed a device-selection error line (`adb: <msg>` or `error: <msg>` with one of the
texts of the table above), the run gets the same `error.kind` and `status` as a native failure
(no device 10, not found 10, multiple 11, unauthorized 12, offline 13), so one failure has one code
whichever path served it. `exit_code` stays stock's own. Success is never reclassified. Only the final non-empty stderr line counts (stock's multi-line
unauthorized hint is recognised as a block), and for `shell`, `exec-out` and `exec-in`, whose stderr may belong to the device, only under the
check below (#91). Stock's line counts for those when stock exited with its own selection-failure code
(1 for `shell`, `exit(EXIT_FAILURE)`, `adb_client.cpp:460`; 255 for `exec-in`/`exec-out`,
`commandline.cpp:1824-1828`; a shell that ran and lost its device exits 255, `commandline.cpp:299`, and
is never reclassified), stdout is empty, stderr is whole lines holding that one line (the 4-line
unauthorized block for status 12), optionally behind stock's `* daemon not running` /
`* daemon started successfully` banner, and a read-only `host[-serial:S]:features` query to the
server (answered by `acquire_one_transport`, `adb.cpp:1434-1443`, nothing sent to a device) fails
with the same kind, so cold and warm calls agree, including `exec-in` and `shell -t/-x`, which have
no native path. The query obeys `--timeout` (status 30 if the budget ends in it) and is capped at 5 s.
Nothing ran on a device: stock fails before it sends the service (`adb_client.cpp:182`): `shell` in
`adb_get_feature_set_or_die` (`commandline.cpp:709`, `:1464-1471`; the FAIL arrives at `adb_status`,
`adb_client.cpp:187`, on the `features` query, `:436`; `error_exit` prints `adb: <msg>` at `:449`),
`exec-in`/`exec-out` at `commandline.cpp:1824-1828` (`error: <msg>`). Limits: stock's version-mismatch
banner and the Windows `adb.exe:` prefix are not recognised, which fails safe at status 20 (`\r\n` is
recognised). A device command can still be misreported if it prints a selection-shaped line and exits
1 (shell) or 255 (exec) cleanly, and either (a) its device vanishes between stock exiting and the query
(about 3.5 ms measured), or (b) for multiple-devices, a second device attaches at any time during the
command; its output stays in `stdout`/`stderr` of the envelope.
A SIGINT, SIGTERM or SIGHUP to adb2 is forwarded to stock, unless that signal was ignored when adb2
started (`nohup`): it then stays ignored, as for stock (Unix; on Windows stock is in a job object
and sees the Ctrl-C itself), so a cancelled run leaves no orphan.

**Output cap.** Captured output (stdout + stderr, and native `shell` / `exec-out` output) is capped by
its encoded size in the envelope: each control byte counts 6 (a `\u00XX` escape), `"` and `\` count 2,
any other byte 4/3 (base64 worst case). The default is 32 MiB (`ADB2_MAX_OUTPUT_BYTES` overrides, in
those units). Past it adb2 stops, kills stock (or closes the stream), and answers `output_limit`,
status 14 (2 stays "usage, nothing ran"), `truncated: true`, no output. Use plain mode with stdout
redirected for large output.
If stock autostarts a server, the run ends when stock does (verified: `--json devices` on a dead
private port returned in 34 ms with the `* daemon started successfully` banner in `stderr`).

## Refused under `--json` (status 2, `usage`)

Commands that do not end on their own, or wait for a person, cannot produce one envelope, so they are
refused instead of hanging. Parsing follows stock's (`adb_shell` getopt `"+e:ntTx"`,
`commandline.cpp:703-770`):
- `shell` with no command after its own options (`shell`, `shell -T`, `shell -tt`, `shell -e x`, `shell --`), and any form whose command words
  join to an empty string (`shell ''`, `shell -T ''`, `exec-out ''`): adbd starts a login shell for an
  empty command (`shell_service.cpp:387-389`);
- `logcat`, `lolcat`, `longcat` unless an option that only reads or sets something is present: `-d`, `-c`,
  `-g`, `-G <size>`, `-S`, `-L`, `-t <n>`, `-p`, `-P <list>`, `-h` (also in clusters `-dv time`, attached
  `-t5`, and long `--clear --buffer-size --statistics --last --tail --prune --help`, from the option table
  of `logcat.cpp:655-683`). `-m <n>` alone does not end on a quiet buffer and is refused. Values are
  consumed, so `-e -d` and `--regex -d` are refused (the regex is `-d`);
- `track-devices`, `track-app`, `track-jdwp`, `jdwp`, `mdns track-services`;
- `wait-for-*` without a time limit (with `--timeout` or `ADB2_TIMEOUT_MS` it is bounded and allowed, see "Time bound");
- `pair HOST` without a code (it prompts on stdin, `commandline.cpp:1789-1797`);
- `backup`, `restore` (wait for a confirmation on the device);
- `raw`;
- `server`, `nodaemon`, `fork-server` anywhere among the global options.

Run them without `--json`, or use a bounded form. Other long-running passthrough commands (a slow
`install`, `bugreport`) are not refused and are not time-limited yet.

## `info` and `settings get|put` (issue #34, adb2-only)

Words stock does not have, so nothing byte-compatible changes (`compat-exceptions.md` section 6). Recipes of named shell
commands; default route is **native** (one shell-v2 call for all commands; the stock recipe, one `adb shell -n '<command>'` per command, only when native declines the global arguments or could not start anything on the device; see "Default route and `via`" below), `--via native` forces the same
commands in one shell-v2 call (`via: "native"`, never stock), `--via stock` is the recipe by request, `--via agent` is usage.
A default-route envelope carries `fallback_reason` only when it fell back to stock. Every envelope has the usual `schema`, `op`, `ok`, `via`, `serial`, `status`,
`duration_ms`; failures use the typed `error.kind` and statuses of the table above (`--timeout` bounds the whole run).

| op | extra fields | notes |
|---|---|---|
| `info` | `info`: `model`, `sdk`, `release`, `abi`, `locale`, `screen {width,height,density}`, `battery {level,status,powered}`, `foreground`, `ime`, `uptime_s`, `data_free_kb` | a field whose command failed or printed something unrecognised is `null`; the envelope is still `ok` |
| `settings get <system\|secure\|global> <key>...` | `values`: object key -> string, or `null` for unset | `settings get` prints `null` for an unset key, so a key whose value is the text `null` reads as unset too. A key whose device command exited non-zero is `null` in `values` **and** listed in `errors` (`{key: exit code}`); the envelope is then `ok: false`, status 20 |
| `settings put <ns> <key>=<value>...` | `results`: array of `{key, value, ok}`; `value` is what a `settings get` right after the put returned | `ok` needs exit 0 **and** a read-back equal to the request; any `ok: false` makes the envelope `ok: false`, status 20 |

Keys are `[A-Za-z0-9_.:@-]`, at most 128 bytes, no leading `-`; values may not contain NUL or a line break, nor be the word `null` (it could never be verified); a key twice,
a global `server` / `fork-server`, an unknown namespace and any option (`--save`, `--restore`: save/restore is #63) are usage errors (status 2) and nothing runs.
Plain mode: `info` prints `key: value` lines (`unknown` for null); `settings get` prints one line per key (`null` as stock's tool
does), and when a key's device command failed the other values are still printed, the failed key's line is empty, one `adb2: settings get <key>: ...` line per failure goes to stderr and the exit status is 1;
`settings put` prints nothing and exits 0, or one `adb2: ...` line per mismatch and exits 1.
If stock adb itself fails (its exit status 1 with nothing on stdout and a last stderr line `<stock basename>: ...` or `error: ...`, the basename being `adb`, `adb.exe` or whatever the stock binary is called) the run stops at that call: `ok: false`, the device-selection kind (status 10-13) when the line is one of those, else `error.kind` `server`, status 14. Not answered under the name `adb`.

Default route and `via`: native; the stock recipe, with `fallback_reason`, when native declines the global arguments or could not start anything on the device (server down or of another version, no `shell_v2`, a setup request that timed out inside a longer `--timeout`, which stock then runs bounded by what is left of it). `--via stock` runs the stock recipe with `fallback_reason: "--via stock"`. With `--json` and no `--timeout` a setup timeout (5 s) is reported as status 30 with `via: "native"`, as `shell --json` does, because stock has no read timeout. With `--json`, a signal adb2 receives during the stock recipe gives status `128+n` and stock's `exit_code`, as passthrough does; plain mode dies of the signal. Stock itself killed by a signal adb2 did not send (OOM kill, crash) stops the recipe at that call: `--json` reports `ok: false`, status 20 and `exit_code` `128+n` with no `error` object, exactly as `shell --json` does for the same death (so it matches the status 20 row); plain mode prints one `adb2: ...` line and ends as passthrough does. Once the service request went out a failure is reported and stock never runs the commands again. A server `FAIL` before any device call (nonexistent serial, several devices) is reported typed (status 10 / 11 ...) with `via: "native"` and no fallback, as `shell --json` does. `via` and `ADB2_VIA_LOG` name the route that ran last.

`serve --stdio` methods `info`, `settings.get` and `settings.put` run the same recipes in one shell-v2 call each; `rpc.discover` and `help --json` list the three rows.

## `screenshot` (#74, adb2-only)

`adb2 [-s SERIAL] [--json] screenshot [-o FILE|-]` writes one PNG, pixel-identical to `adb exec-out screencap -p`
(stock's PNG bytes differ from run to run, so exactness is a pixel comparison, `bench/probes/screen-ui/rawenc/src/bin/pixcmp.rs`).
- **Native route** (default, `--via native`): one `shell,v2` call (no PTY) running `screencap | <agent> encode png-fast`.
  The agent (`adb2-agent-<triple>` in the agent folder) is pushed once and verified like `serve`'s. Header of the raw frame:
  `w, h, format, dataspace`, four little-endian u32 (`frameworks/base/cmds/screencap/screencap.cpp:246-255`, android-17.0.0_r2).
  The encoder accepts only RGBA_8888, dataspace word 1 (sRGB), every alpha 255, a 16-byte header and exactly `w*h*4` pixel bytes
  (it writes stock's `sBIT 08080808` and `sRGB 00` chunks after IHDR); anything else makes it exit 2 (wrong byte count: `screencap` failed
  or was cut short), 3 (format, dataspace, alpha or size not verified) or 4 (I/O) with one line on stderr and nothing on stdout. The
  dataspace word is `dataSpaceToInt` (1 sRGB, 2 Display-P3, 0 any other: `frameworks/base/cmds/screencap/screencap.cpp:113-121`,
  android-17.0.0_r2), not an `ADATASPACE_*` value. The host also checks the PNG signature, IHDR and the closing IEND before it writes the file.
- **Fallback** (default route, never with `--via native`): the stock recipe `exec-out screencap -p`, with `fallback_reason`,
  when the device lacks `shell_v2`, no agent exists for the ABI, adbd runs as root, the global arguments have no native path, the
  encoder exited non-zero, or `screenshot` got arguments other than `-o` (they go to `screencap -p` as written: `-d <id>`). A screenshot
  only reads the device, so stock may run after a failed attempt. `--via stock` runs it directly. `--via agent` is a usage error.
- **Output**: `-o FILE`. Only a regular file or `/dev/null` can be a target; any other device (a tty can block a write), a pipe,
  socket, directory or block device is a usage error before any device work, and again if the target changes between that check and the
  write (every open is non-blocking and checked with `fstat` on its descriptor, so a swap fails at once, never hangs; that checked descriptor is the one written only for `/dev/null`, a regular file is written to the `O_EXCL` temporary file and renamed).
  A regular file, existing or new, also through a symlink or a dangling one (written at the path the link points to), is replaced through
  a new file with a short random name (`.adb2-XXXXXXXX`, `O_EXCL|O_NOFOLLOW`) in the same directory and a rename. The replacement keeps the
  old file's permission bits and is a new inode, so hard links to the old file are not updated. A failure (a directory where the temporary
  file cannot be made, a file that is not writable, as shell `>` refuses too, a full disk) never leaves a partial file or loses the old one:
  plain mode `adb2: cannot write '<file>': <error>` on stderr, exit 1; `--json` `error.kind` `server`, status 14. `/dev/null` is written
  directly. The PNG goes to stdout in plain mode with no `-o` or `-o -` (refused when stdout is a terminal). The file name is kept as
  bytes, not text. `--json` needs `-o` (the envelope owns stdout) and refuses an `-o` that is its own
  stdout (same device and inode as descriptor 1, or `/dev/stdout`, `/dev/fd/1`), unless that is `/dev/null`, as a usage error before any
  device work.
- **Warm and cold.** A warm shot is one device round trip: one `shell,v2` command that checks the agent (owner `-O`, executable, size of the
  content-addressed file, and a root-adbd guard) and runs `screencap | agent encode png-fast`; the ABI is not queried and nothing is hashed
  on the device (the file name is the content hash and was verified when it was pushed).
  **A cold call costs exactly what stock costs.** The host keeps a record per server, device serial and agent build
  (`$ADB2_STATE_DIR`, the resident agent's state directory) that the agent was installed and run once. With no record the call sends no
  probe and nothing on its own connection: stock `exec-out screencap -p` takes the shot, and after the shot is written the process starts
  a detached helper (`adb2 ... -s SERIAL screenshot --install-agent-background`, started like the resident agent's background start:
  its own process group, stdio closed, no inherited descriptors) and exits. `--json`: `via: "stock-adb"`, `fallback_reason` starting
  `agent-installing-background`, `agent_installed: false`: the agent lands within ~0.5 s of the call (measured on the A04). A call 2 that comes back-to-back, inside that window while the helper is still pushing, is stock too and costs a little more than stock once per device per agent build: +55 ms on the home screen and +39 ms on Settings (0.97x of stock), A04 over USB 2.0, n=13 [M] (`bench/results/screenshot-fast/20261222-002555-a04-r9`, in this PR; the A04's serial is redacted as `<A04>`). The helper takes a per-device lock of its own (`dev-*.install`, the resident agent's guard mechanism under another name, so `agent up` and session starts are never blocked by it; one
  helper per device, a second exits at once), pushes to a temporary name and renames, runs the agent once, and only then writes the install
  record. Its hard deadline is 30 s (`HELPER_DEADLINE`); it prints nothing, changes no device setting, and when the server or device is
  gone or the deadline passes it removes its own `.part` file (only if a push had started) and exits quietly. `ADB2_BG_DEADLINE_MS` can shorten the deadline in debug builds only. At most one helper is started per device per 30 s, so a
  helper that keeps failing is not respawned on every call. If stock cannot run at all, the call installs inline and captures natively.
  **No writable state directory** (`$ADB2_STATE_DIR`, `$XDG_STATE_HOME`, `$HOME` unset or read-only): no record can prove an install, so the call probes and completes the install inline after stock's shot, and `fallback_reason` (`agent-installing-complete`) says so. **Global options go before `screenshot`:** `--json`, `--via`, `--timeout`, `--idle-timeout`, `-s` after it are a usage error (exit 2) with that hint, not screencap arguments; real `screencap` arguments such as `-d ID` still take the stock route. **Opt-out:** `ADB2_NO_BACKGROUND=1` means adb2 never installs the agent itself: no helper, no inline install. Without an install record the call is stock with no probe and no push (`fallback_reason` starting `agent-not-installed`, which says to run `adb2 agent up`); with a record the call probes, and a miss (wiped device) is stock too and forgets the record. `adb2 agent up` deploys the same content-addressed file and writes the install record, so after it the next call is native. With no writable state directory the opt-out probes on every call (no record is possible), so a call is warm once the agent is on the device. (`--via native` is an explicit request and still installs.) Without the opt-out, if there is a record but the probe misses (a wiped or reflashed
  device) the record is cleared and that call does the inline install: stock takes the shot while a second connection installs the agent
  (`fallback_reason` starting `agent-installing:`). Once stock has delivered, that install gets 200 ms more; a push still running is
  abandoned (its connection closes with the process) and this process's temporary files are removed, so the call costs stock + the grace (up to 200 ms,
  cut at `--timeout`) + that cleanup, which the run's `--timeout` deadline bounds. An abandoned push is remembered per server, device serial
  and agent build, and the next inline install lets the install finish after stock's shot, bounded by `--timeout` (`fallback_reason` starts
  `agent-installing-slow-link`; if `--timeout` is too short for the push the flag stays and `fallback_reason` starts
  `agent-install-timeout`). With no writable state directory nothing can remember an abandoned push, so every probe miss does this complete install
  (`fallback_reason` starts `agent-installing-complete`): one slow call, then native, because every call probes. If the push is slower than `--timeout` there is nowhere to remember the failure, so every call pays up to `--timeout`; the remedies are a writable state directory, or `ADB2_NO_BACKGROUND=1` plus `adb2 agent up`. An install must finish by `--timeout` minus a short reserve on both routes; a `--via native` install cut off
  by it gets the same cleanup, sent only when that call started a push. `agent_installed` is true only after the pushed agent was run
  once and started. An agent that is on the device but cannot be executed
  (exit 126/127) is not "missing": `fallback_reason` starts `agent-exec-failed`, `agent_installed` is false, and later calls skip the
  warm probe for that server, device serial and agent file for 10 minutes and go straight to stock. `--via native` never uses stock: with no agent it installs first, then
  captures natively, which can be slower than stock once. Success envelope: the usual fields plus
  `path`, `bytes`, `width`, `height`, `format: "png"`, and on the native route `encoder: "png-fast"`, `agent_pushed`.
- **Failures** (JSON): `usage` 2; device selection errors typed as for `shell` (10-13); `timeout` 30 (`--timeout`, else a 30 s default for the
  whole run, so no wait is unbounded); `protocol` 14 when stock printed text instead of a PNG (`exec-out` has no exit status; the text, e.g.
  `screencap`'s own error, is in `error.message`); `server` 14 for `--via native` when the native route could not produce a PNG; stock's own
  failure `20` with `exit_code`. Plain: `adb2: <message>` on stderr, exit 1 (124 on timeout, 2 usage).
- Plain-mode `exec-out screencap -p` keeps stock's bytes (this contract's plain-mode rule), so it is not rerouted; use `screenshot`.
Covered by `crates/adb2-cli/tests/screenshot.rs`, `crates/adb2-core/tests/screenshot.rs`, `crates/adb2-agent/src/pngenc.rs`.

## `wait boot` and `wait log` (issue #35, adb2-only, read-only)

`adb2 [globals] wait boot [--interval-ms N]` and `adb2 [globals] wait log <regex> [--tag T] [--interval-ms N]`. Global options go before `wait` (`wait boot --timeout 5` is a usage error that says so). Stock has no `wait` command (`adb: unknown command wait`).

| | |
|---|---|
| `wait boot` | ends when `getprop sys.boot_completed` is `1`; keeps waiting while the device is absent or offline (`no_device`, `device_not_found`, `offline`); `unauthorized` and `multiple_devices` end it at once |
| `wait log` | ends on the first line logged after the call that matches the regex (logcat's dialect); older lines never match; `--tag T` limits it to one tag. `--tag adbd` (also `adbd:V`) is a usage error: adbd logs every service request, so a wait on its tag would match its own polls |

Envelope: `op` `wait boot` / `wait log` (a usage error found before the wait starts carries `op` `wait`: bad arguments, `--tag adbd`, `--via agent`, an explicit `--idle-timeout`; `--via native` with global arguments native cannot carry, such as `-a`, is also status 2 and `kind` `usage` but carries `wait boot` / `wait log`), `ok`, `via` (`native` or `stock-adb`), `fallback_reason` (the default route is the stock poll recipe until a benchmark flips the `wait` row), `serial`, `transport_id`, the kind's fields (`boot_completed`; `line`, `tag`, `message`, `since`), `waited_ms` (start of the wait to the verdict, device-absent retries included), `polls` (device rounds plus setup attempts that found no device, on the native route and in serve; the stock route counts one per probe round),  `interval_ms` (default per kind, `--interval-ms` 50..3600000), `status`, `duration_ms`. Both routes give the same envelope once `via`, `fallback_reason`, `transport_id`, `waited_ms`, `polls`, `duration_ms` are dropped.

Statuses: 0 met; 2 usage (nothing runs); 10-13 device selection; 14 server, protocol or a cut stream; 30 timeout (plain 124); 20 when logcat exits non-zero or the native device loop exits non-zero before the budget (`exit_code`, `message`; no `error` object). A timeout has `ok:false`, `error.kind` `timeout`, `waited_ms`, `polls` and `last` (the fields of the last complete round). Defaults without `--timeout` or `ADB2_TIMEOUT_MS`: boot 180 s, log 60 s [E]; a default says so in the message. A wait never applies the idle timeout (the 60 s JSON idle default does not cut a silent wait); an explicit `--idle-timeout` above 0 is refused (status 2). Plain mode prints the matching log line (nothing for boot) and exits 0, 1, 2 or 124 (a signal that ended the stock child ends adb2 by dying of that signal, so a shell shows 128+n and `subprocess` shows a negative return code; a core-dump signal such as SIGSEGV or SIGABRT exits 128+n instead; JSON mode gives status 20 with `exit_code`: `helpers/wait.rs:581` calling `passthrough/unix.rs:240` `die_of`. A signal that adb2 itself receives is covered by the general signal text ("A SIGINT, SIGTERM or SIGHUP to adb2 is forwarded to stock..."), not restated here).

No repeat: after the service request a native timeout or a cut stream is final (never stock, never reopened). `serve --stdio` has `wait.boot` and `wait.log` (always shell-v2, same frame, `interval_ms?`, `timeout_ms?`); a long wait holds the session because replies are ordered.

## `ready`, `wait gone`, `wait activity`, `wait cool` (issue #35 PR 2, adb2-only, read-only)

`adb2 [globals] ready [--boot] [--min-free-mb N] [--unlocked]`, `wait gone <package[:process]>`, `wait activity <pkg[/Activity]>`, `wait cool [--max-temp C]`, each with `[--interval-ms N]`. They share the frame of `wait boot` / `wait log` above: same envelope head, `waited_ms`, `polls`, `interval_ms`, `via`, `fallback_reason`, the same two routes (default: the stock poll recipe, one `adb shell -n` per probe per round; `--via native`: one shell-v2 stream with the same probes in a device-side loop), the same statuses, no repeat after the service request, no idle timeout, and global options go before the word (`ready --timeout 5` is a usage error that names `ready`). Stock prints `adb: unknown command ready` / `wait` (exit 1).

| | ends when | fields | interval, default timeout [E] |
|---|---|---|---|
| `ready` | `sys.boot_completed` is `1` and the package manager answers (`pm path android` exits 0 and prints `package:...`), and with `--min-free-mb N` the `Available` column of `df -k /data` is at least N MiB, and with `--unlocked` the keyguard is not showing | `boot_completed`, `package_manager` (`true`/`false`), `data_free_mb` (KiB / 1024, rounded down; `null` if `df` failed), `min_free_mb` (`null` if not given), `keyguard_locked` (`isKeyguardShowing` of `dumpsys window`; `null` when the line is missing) | 500 ms, 180 s |
| `wait gone <pkg>` | `pidof <pkg>` exits 1 and prints nothing; a package that is not running when the wait starts ends it on the first round (`polls` 1) | `pids` (the pids of the last round, `[]` when gone) | 100 ms, 30 s |
| `wait activity <A>` | the resumed activity (first `ResumedActivity` line of `dumpsys activity activities`) is `A`; `pkg/.X` and `pkg/pkg.X` are the same component, and a bare `pkg` matches any activity of that package | `activity` (resumed component in the `pkg/pkg.X` form, `null` when none), `wanted` (also normalised) | 250 ms, 30 s |
| `wait cool` | battery temperature (`cmd battery get temp`, tenths of a degree C; `dumpsys battery` `temperature:` where the command is missing) is at most `--max-temp C` (0..100, default 35.0 [E]) | `battery_c`, `skin_c` (hottest finite `mType=3` value of the live `Current temperatures from HAL:` block of `dumpsys thermalservice`, by type, never by name; `null` if the block is absent (the cached block is never read: it can be older) or holds no finite value, NaN included), `thermal_status` (`Thermal Status: N` of the same dump; `null` if absent), `max_temp` | 5000 ms, 900 s |

Parameters: `pkg` is `[A-Za-z0-9_.]+` with an optional `:[A-Za-z0-9_]+`; an activity is `pkg` or `pkg/Class` over `[A-Za-z0-9_.$]`; anything else is a usage error before anything runs. `skin_c` and `thermal_status` are reported, never a gate.

`ready --boot` is the default spelled out (boot and the package manager are always part of `ready`; only `ready` accepts it). `ready` never changes the keyguard and never presses a key: `keyguard_locked` is information, and `--unlocked` only waits for the user or another tool to unlock. A `null` keyguard does not satisfy `--unlocked`.

Statuses are those of `wait boot`, plus: `ready --min-free-mb N` that ends (budget spent) with less than N MiB free as the only unmet condition is status 20: `ok:false`, `reason` `data_free_below_min`, `message`, `waited_ms`, `polls`, `interval_ms`, `last`, and no `error` object (plain mode: stderr message, exit 1). Status 20 needs free space to be the only unmet condition: booted, package manager answering and (with `--unlocked`) unlocked. A `ready` that ends booted but with the package manager silent or the keyguard still showing under `--unlocked`, whatever the free space, or that never boots, is the usual timeout (30, plain 124), so the cause an agent should act on is in `last`. Like `wait boot`, `ready` can win on the old boot right after a reboot (until adbd drops, the old boot reads `boot_completed` `1` and the package manager answers): wait for the device to go away first. `wait gone`: `pidof` exiting with any status other than 0 and 1, or printing something that is not a pid list, is status 20 with `exit_code` (pidof's) and `message`. `wait cool`: a temperature the probes cannot read (`battery_c` `null`) is a round that did not pass; the wait runs on to its timeout, whose `last` shows the nulls. A cut stream: the native route ends every kind with status 14 (`protocol`). On the stock route `adb shell` exits 255 when the stream ends without an exit packet (`client/commandline.cpp:299`, android-17.0.0_r2): `wait gone` maps that to 14 as well, while the other kinds read a 255 probe as an unanswered probe and keep polling to the timeout (30), except `wait log`: status 14 (`protocol`, "the device clock read ''") when the cut hits its first call, the clock probe, and status 20 (`exit_code` 255) when it hits a `logcat -d` poll. Device absence: `ready` keeps waiting like `wait boot` (and counts the retries as polls); `wait gone`, `wait activity` and `wait cool` end at once with 10-13 (nothing to observe on a missing device).

Plain mode: `ready` prints `key: value` for each field of the table, `wait activity` the resumed component, `wait cool` the battery temperature (`36.3`), `wait gone` nothing; exits as `wait boot`. Temperatures are JSON numbers with a decimal point (`38.0`).

`serve --stdio` methods: `ready {min_free_mb?, unlocked?}`, `wait.gone {package}`, `wait.activity {activity}`, `wait.cool {max_temp?}`, each with `interval_ms?` and `timeout_ms?`, always shell-v2. A `ready` whose deadline ends with free space as the only unmet condition is error `-32000` with `data.kind` `data_free_below_min` and `data.exit_code` 20; every other timeout is `-32001` as for `wait.boot`.

## Registry

Native ops are `adb2_core::ops::Op` implementations (`NAMES`): a typed request and response per op,
with output streamed into the writers of `Io`. Plain mode renders the result as stock does; JSON
mode renders it as above. Both modes call the same `Op::run`.

## `ui dump`, `ui find` and `ui release` (#73)

`adb2 [-s S] [--json] [--via auto|agent|stock] ui dump [--idle MS] [--ttl SECS]` prints the UI tree XML:
exactly the bytes `uiautomator dump <f>; cat <f>` gives, nothing else (plain mode). `ui release` frees the
UiAutomation slot. Serve methods: `ui.dump` (`serial`, `idle_ms`, `via`, `ttl_secs`), `ui.find`, `ui.release`.

- **Helper route** (default, `--via agent`): a resident `app_process` (jar embedded in adb2, pushed on demand to
  `/data/local/tmp/adb2-ui-<hash>/`, shell uid, no root, no APK) answers over the resident agent's authenticated
  session (`docs/agent-protocol.md`, "UI helper"). With no helper running, `ui dump` starts one inline.
- **The slot is taken lazily and given back.** The helper listens without holding UiAutomation; the first `ui` request
  connects it, `ui release` and the ui idle TTL disconnect it. While it is connected, stock `uiautomator dump` is killed
  (exit 137) and so are Appium/instrumentation starts. `ui release` disconnects first and ends the helper process (nothing
  else lives in it yet), and the helper stops accepting before it answers, so a `ui dump` right after a `ui release`
  starts a fresh helper. Our own connect never kills an owner: "already registered" is answered `ui_slot_busy` and the owner is left alone.
- **TTLs** count from the end of the last request; an open silent connection keeps neither alive. Two clocks: the ui
  idle TTL (frees the slot) counts only `ui` ops, the process TTL counts every op. `--ttl SECS` (or `ADB2_UI_TTL_SECS`,
  also honoured by `serve` and by `ttl_secs`) is the ui idle TTL, default 120, range 1..=86400. When one is given it
  rides in the dump request, so it applies to a warm helper too and the latest one wins; a dump without one leaves the
  helper's TTL as it is. A bad flag or variable is a usage error (status 2); the variable
  is read only on the helper routes (not `--via stock`), and empty means unset. The helper process itself ends after 300 s
  without any request (or after the ui TTL, if longer).
- **A full helper** (16 open connections, e.g. 16 idle `serve` sessions) answers a new client with a busy marker before any
  handshake: `--via agent` gives `ui_busy` (20), `auto` runs the recipe with a `fallback_reason` (stock then fails with
  `ui_slot_busy` while the helper holds the slot), and `ui release` gives `ui_busy` ("did not happen"), never `released:false`.
  A release cannot reach a full helper either: close idle sessions and retry.
- A helper's own failure (`other`: no dump file, a failed connect) is a fallback reason on `auto` and `ui_unavailable` on `--via agent`.
- **Stock route** (`--via stock`, and `auto` when the helper cannot be used): `uiautomator dump F` with a fresh `F`
  per call, then `cat F`, in one `adb shell` call. Stock exits 0 with `ERROR: could not get idle state.` on stderr and
  leaves the previous file; the recipe removes `F` first and checks the text, the status and the file header, so a stale
  tree is never returned. `fallback_reason` names why stock ran (jar or API < 30 missing, root adbd, bad proof, a full helper, the helper's own
  `other` error, no state dir).
  Stock's wait is fixed at 1000 ms, so `--idle N` with N != 1000 is an error there, never a silent change.
- **Typed errors are the same on both routes** (`error.kind`, status):

  | kind | status | helper route | stock route |
  |---|---|---|---|
  | `ui_not_idle` | 20 | `not_idle` | `ERROR: could not get idle state.` |
  | `ui_no_root` | 20 | `no_root` | `ERROR: null root node returned by UiTestAutomationBridge.` |
  | `ui_slot_busy` | 20 | `already_registered` (a foreign owner, left alone) | `uiautomator` killed, exit 137 |
  | `ui_busy` | 20 | our own helper at its 16-connection limit (`--via agent`, `ui release`) | not used: `auto` runs the recipe |
  | `ui_no_match` | 20 | `ui find` only: the dump has no node with that text, id or description (plain exit 1) | same |
  | `ui_unavailable` | 14 | helper could not be used (`--via agent`) | the recipe failed otherwise |
  | `device_not_found`, `no_device`, ... | 10-13 | device selection failed (any route, `--json`) | same |
  | `timeout` / `usage` | 30 / 2 | | |

- Envelope: `{"op":"ui dump","ok":true,"via":"agent"|"stock-adb","helper":"warm"|"started","fallback_reason"?,"idle_ms":N,"bytes":N,"xml"|"xml_b64":...}`
  (`serve`: `via` `agent` or `shell-v2`). `ui release` without a host secret yet answers `released:false` without touching the device.
  `released` in the `ui release` envelope: `true` = this host's helper was running and is gone now (released by this call, or a close seen on the release's own fresh connection shows a concurrent one ended it); a closed cached `serve` session counts as first contact (its close can be old), so finding no helper then is `false`; `false` = no helper of this host was found running at first contact, so nothing was released, and the slot may still be held by another owner (another host's helper, Appium, `uiautomator`): a stock dump can still give 137. `ok:true` therefore does not mean "slot free". `ui release` ends the helper process but leaves `/data/local/tmp/adb2-ui-<hash>/` (jar, secret, `start.out`) so the next start reuses the hash-checked jar. "Within 1 s of a release" means the slot is free at once; a stock dump after it still takes its own ~2 s.

### `ui find` (#73 slice 3)

`adb2 [-s S] [--json] [--via auto|agent|stock] ui find (--text T | --id ID | --desc D) [--contains] [--idle MS] [--ttl SECS]`
lists the nodes of the current screen whose `text`, `resource-id` or `content-desc` equals the value (`--contains`: contains
it; exactly one selector, never empty). The match runs **on the host**, on the dump the route produced: the helper route's
and the stock recipe's dump are the same bytes, so `--via agent`, `auto` and `--via stock` give the same matches (a
`ui dump` is about 30 KB; an on-device find op would save that transfer only, so none was built). The parser is
`adb2_core::uifind` (sans-IO, shared with #37's compact model), a scanner of the fixed shape `uiautomator dump` writes.

- **Plain output:** one line per match, in document order, tab separated: index path (`0/1/3`, the position among the
  `<node>` siblings at each level), `cx cy` (tap point: the middle of the bounds, rounded down), `l,t,r,b`, class,
  resource-id, text, content-desc. A backslash, tab, newline or CR inside a value is written `\\`, `\t`, `\n`, `\r`, so a
  line is always one record. Nothing else on stdout.
- **No match is typed, not an empty success.** Plain: stdout empty, stderr `adb2: ui find: no node has text "X"` (or
  `resource-id`, `content-desc`, with `containing` for `--contains`), exit 1. JSON: `ok:false`, `error.kind` `ui_no_match`,
  status 20, with `count:0` and `matches:[]` still in the envelope. Other failures are the `ui dump` ones (table below);
  a document that is not a dump is `ui_unavailable` (14), also for a dump that is cut short (no closing `</hierarchy>`, an unclosed or stray `</node>`): the dumper logs a failed write and exits 0, so a partial file must never read as "no such node". `ui dump` refuses a cut file on both routes (`--via stock`, and the helper's reply, which is the same file read back), and in `serve`'s `ui.dump`; a cut helper reply is final (`ui_unavailable`, 14, no fallback to stock on any `--via` route (the /dev/tty passthrough releases and runs stock, see below): the helper still holds the UiAutomation slot, so stock would be killed, and it would read the same storage; the slot bookkeeping stays as for a good reply). The `uiautomator dump <file>` passthrough (file form) mirrors stock: it writes the cut file and exits 0. The `uiautomator dump /dev/tty` passthrough goes through the same check on the helper's reply: a cut reply releases the slot and runs stock, so the user sees stock's own output (intended).
- **Envelope:** `{"op":"ui find","ok":true,"via","helper"?,"fallback_reason"?,"idle_ms","query":{"by":"text"|"id"|"desc","value","contains"},"count":N,"matches":[{"path":[0,1,3],"text","resource_id","content_desc","class","package","bounds":[l,t,r,b],"center":[x,y],"clickable","enabled","focused"}]}`.
  No `xml` field: `ui dump` returns the tree.
- **Serve:** `ui.find` takes `ui.dump`'s params (`serial`, `idle_ms`, `via`, `ttl_secs`) plus exactly one of `text`, `id`, `desc`
  and optional `contains`; the result is the envelope's fields without `schema`/`op`/`ok`/`status`. No match is error `-32000` with
  `data` `{"kind":"ui_no_match","count":0,"matches":[]}`. `via` is `agent` or `shell-v2` (the recipe in the session).
- **Stock recipe** (`--via stock`, runnable by hand): `adb shell 'uiautomator dump F; cat F'` (check stderr), then parse the XML.
  `--idle N` with N != 1000 is an error there, as for `ui dump`.
- **Measured** (emulator Pixel_10_b, API 37, TCP, release build, same session as stock, drift between the two stock blocks <= 0.4% [M], `bench/results/ui-find/20261222-055214-emulator`): stock recipe 2030 ms; `ui dump` warm from a fresh process 9.7 ms through a bash wrapper (7.7 ms alone), the `exec-out uiautomator dump /dev/tty` passthrough served by the helper 9.5 ms against 2005 ms, `ui.dump` / `ui.find` inside one `serve` session 3.2 / 3.1 ms against 1995 ms for the same session's own shell-v2 recipe, cold (no helper process) `ui dump` 1239 ms. One-shot `ui find --text` from a fresh process (bash wrapper on both arms) is about 200x the stock recipe: 9.78 / 10.00 ms against 2017.7 / 2014.2 ms, 201-206x [M] (audit run, `bench/results/ui-find/20261222-101051-emulator-audit2-find`; the 9.5 ms, 215x, of the run above was not reproduced). Helper idle CPU 0 clock ticks in each of two 30 s windows (slot held; slot dropped), process gone 303 s after its last request (TTL 300 s). A04 over USB 2 (SM-A045F, Android 14, `bench/results/ui-find/20261222-060508-a04`, stock drift <= 1.3%, load1 3.9-4.3 [M]): stock recipe 3154 ms; `ui dump` warm from a fresh process 30.8 ms alone (36.2 ms wrapped), `ui find` 29.5 ms, the served passthrough 30.2 ms, serve `ui.dump` 18.0 ms and `ui.find` 16.7 ms (medians; 28 and 16 of 100 calls took longer than 20 ms), cold 2511 ms against 3133 ms. The acceptance target of 20 ms for a fresh-process one-shot is missed on USB (met in serve at the median); the per-phase split (A04, N=40 [M], `bench/results/ui-find/20261222-063609-phases`; the differential's counts are in `20261222-a04-diff-summary`) is: device dump 16.7 ms, process start 5.7, greeting plus handshake 5.6, socket open and server 2.3, output and exit 1.3. The dump plus the process floor (3.2 ms) is already about 20 ms, so a fresh-process one-shot of 20 ms is not reachable on the A04 even with no handshake (a handshake fold would give about 26 ms [E]); `serve` (18.0 ms) is the form that meets the target at the median (28 of 100 `ui.dump` calls took longer). Approaches: `docs/research/ui-dump-latency.md`.

### `ui tap` and `ui type` (#37 PR 1)

`adb2 [-s S] [--json] [--via auto|agent|stock] ui tap (--text T | --id ID | --desc D) [--contains] [--idle MS] [--ttl SECS]`
`adb2 [-s S] [--json] [--via auto|agent|stock] ui type [--idle MS] [--ttl SECS] [--] TEXT`

Two phases. The **read** phase dumps and matches exactly as `ui find` does (same `--via`, `--idle`, `--ttl`, `--timeout`,
`fallback_reason` and typed errors; it may retry and fall back, because it only reads). The **act** phase writes one `input`
request. Once written it is never retried and never moved to another route, and a read that fell back still gets one act; a
timeout or a cut stream after that is reported with `may_have_run: true`. Every refusal before it has `may_have_run: false`
and sends no `input` at all, usage errors included. The same holds in `serve`.

The two phases have their own routes. `help --json` shows the read as `read_route` and the act as `route`.

| `--via` | screen read | `input` sent over (`act_via`) |
|---|---|---|
| `auto` (default) | as `ui find`: the helper (started when none runs), else the stock recipe, with a `fallback_reason` | stock adb (`stock-adb`) |
| `agent` | the helper, never falls back | adb2's own shell v2 (`native`) |
| `stock` | the recipe through stock adb | stock adb (`stock-adb`) |

- **The native act is opt-in** (`--via agent`) until it has a USB phone run (ADR-0004). No speed claim is made for either command.
- **The slot.** `auto` reads through the helper, so `ui tap` / `ui type` work after `ui find` / `ui dump` left it holding
  UiAutomation. `--via stock` behaves as `ui dump --via stock`: while our helper holds the slot, stock `uiautomator` is killed
  and the command is `ui_slot_busy` with `may_have_run: false`; `ui release` frees the slot.
- **`--idle N`** (N != 1000) works on `auto` and `agent` through the helper. It is refused with `--via stock` (`usage`), and on
  `auto` when the helper cannot be used (`ui_unavailable`), because stock's wait is fixed.
- **Device.** Both phases, and the envelope's `serial`, use the device the command selected, wherever `-s/-t/-d/-e` stands
  (a TEXT after `--` is never read as one), else `ANDROID_SERIAL`. When that names no one device (nothing, `-d`, `-e`), adb2
  asks the server once for the transport id (`host:tport`) before the read and holds both phases to it: a device swapped in
  between is never acted on, the act fails with `may_have_run: false`. No or several devices keep their usual kinds and
  statuses. On `auto` the CLI first runs stock `start-server` when the server is absent or of another version, as stock would;
  ids do not survive a server restart, so one that restarts during the command is not covered. **`--via stock` is not
  pinned:** stock picks the device for each of its two calls, so pass `-s` (or `-t`) if devices can come and go.
- `ui tap` taps the centre of the one matching node; a node that is not `clickable` is still tapped (a label inside a clickable row).
- `ui type` types into the node that has input focus; it does not tap. TEXT is printable ASCII (space to `~`), 1 to 500
  characters. It is checked before the device is contacted. A TEXT starting with `--` goes after `--`; a TEXT that is exactly
  `-d`, `-e`, `-s` or `-t` must too. The text is never echoed: not in the envelope (only `length`), not in a message (a bad
  option's value is left out) or a log. `target` therefore has no `text` and no `content_desc`: on the focused field either
  can hold what was typed before. It is on the command line of the `adb shell input text` process whenever `act_via` is
  `stock-adb`, as with stock.
- **What is sent.** `input text '...'` calls joined with `&&` in one shell request. A literal `%s` is split between two calls,
  because `input text` turns `%s` into a space (`InputShellCommand.java` `sendText`, android-17.0.0_r2). Long text is cut into
  calls of 32 characters: the platform drops key events older than 10 s and every event of one call has the same time, so
  one long stock call can type only a prefix and exit 0 on a slow device (`KeyCharacterMap.cpp:289`, `InputDispatcher.cpp:137`, android-17.0.0_r2; measured on an API 37
  emulator, `bench/results/ui-tap/20261222-113016-emulator-input-text/`).
- **What `ok` means:** the input was injected and `input` exited 0 and printed nothing. It does not mean the app reacted:
  `effect` is `"not_checked"`. Autocorrect or an input filter can change what the field holds.

| case | `error.kind` | status | `may_have_run` |
|---|---|---|---|
| text outside the set or over 500 characters | `ui_text_unsupported` | 2 | false |
| empty text, bad options | `usage` | 2 | false |
| no match | `ui_no_match` | 20 | false |
| more than one match (listed in `matches`) | `ui_ambiguous` | 20 | false |
| node disabled, or empty or inverted bounds | `ui_not_tappable` | 20 | false |
| no focused node | `ui_no_focus` | 20 | false |
| `input` exited non-zero or printed something | `ui_input_failed` | 20 | true |
| the act request's output was cut | `ui_unavailable` | 14 | true |
| deadline before / after the request was written | `timeout` | 30 | false / true |
| read-phase errors | as `ui find` | | false |

- **Envelope:** `{"op":"ui tap","ok":true,"via":"agent"|"stock-adb" (the read),"act_via":"native"|"stock-adb","helper"?,"fallback_reason"?,"idle_ms":N,"query":{...},"target":{node as in `matches`},"tapped":[x,y],"effect":"not_checked"}`.
  `ui type`: `"length":N,"target":{...}` (no `text`, no `content_desc`) in place of `query` and `tapped`. Errors add
  `may_have_run` and `error`; `act_via` and `tapped` are present only when the request was, or may have been, written; a tap
  without exactly one match has `count` and `matches`.
  Plain mode prints nothing on success; an ambiguous tap lists the matches on stderr (the `ui find` line format).
- **Serve:** `ui.tap` takes `ui.find`'s params; `ui.type` takes `serial`, `text` (the text to type), `idle_ms`, `via`, `ttl_secs`.
  A `serial` that is not a string (`null` included) is `-32602` with no device contact.
  The session has no stock child: the act is one request on its own shell v2 on every `via`, so `act_via` is `shell-v2`, and
  `via` says how the screen was read (`agent`, or `shell-v2` for the recipe). Errors are `-32000` (`-32001` timeout, `-32602` `ui_text_unsupported`, params) with `data.kind` and
  `data.may_have_run`.
- **Stock recipe** (`--via stock`, runnable by hand): `adb shell 'uiautomator dump F; cat F'`, parse, then `adb shell input tap X Y`
  or `adb shell input text '...'`.
- **Limits:** chunking makes a stale drop unlikely, it cannot rule it out, and `ok` cannot see one. A text with many `%s`
  runs one `input` per split and, on a slow device, can outlast the deadline after part of it was typed (`may_have_run: true`).
- **Not in this release:** `--stable` (#163), non-ASCII text, `ui type` with a selector, post-action confirmation, `eN` refs.

### `uiautomator` through `shell` / `exec-out` while our helper holds the slot (#73 slice 2)

Stock `uiautomator dump` is killed (137) while our helper holds UiAutomation, so `shell` and `exec-out` (plain and
`--json`; also under the name `adb`) look at the command before they run it. Only two kinds of command do anything
different: one that names `uiautomator` (a token `uiautomator` or `*/uiautomator`, also in a non-UTF-8 argument), and a
`shell` with no command, as stock's own option parser reads it (`shell`, `-e none`, `-x -e none`, `--`, `''`: lines on stdin may start
`uiautomator`). An option stock rejects locally (`-e` with a value that is not one byte or `none`, or no value; an unknown option) and `-n` (stdin
closed, nothing is read) are not sessions: nothing is released. Nothing else reads anything extra.

- **Is a helper alive? Ask it.** A command that names `uiautomator` always makes one connect-only probe to the helper of this
  host's secret on the selected device (against about 930 ms for a stock `uiautomator` run). Measured [M] in `bench/results/ui-passthrough/20261222-034432-emu/overhead.json` (release builds, merge base f1feae5 against cc346d2, interleaved, N=40, load1 5.3, a host secret seeded so the probe connects, binary sha256 recorded, a counting proxy confirms the probe's `localabstract:` open): `shell echo uiautomator` +0.69 ms median (7.25 to 7.94; min +0.63), `shell uiautomator` +2.8 ms median inside about 927 ms (min -6.6: not visible), `shell true` -0.01 ms and a no-command `shell` -0.03 ms (no probe).
  No marker is needed, so a helper started by an adb2 that keeps none is found too: it runs another jar, so it is only released.
  The probe has its own deadline, a quarter of what `--timeout` leaves and at most 300 ms: when it ends, stock runs unreleased and
  has the rest of the budget (it shared the caller's deadline once, and `--timeout 280` turned a call stock completes into rc 124).
  No socket, or a close before the greeting, means no helper and the command runs as before; any other probe failure (busy, a
  squatter, transport) runs stock with no release. adb2 never starts a helper for a passthrough command.
- **The marker** gates only the no-command `shell` (a probe on every interactive shell would cost too much). `ui dump` (and every served
  passthrough dump) writes one file per (adb server, device selector spelling): `<state dir>/ui-live.<h(addr)>.<h(key)>`, content
  `addr key expiry ttl`, written atomically (temp file and rename), so writers never share a read-modify-write. The expiry is a
  timestamp taken after the reply, plus the TTL **the helper reported in that reply** (replies of `0x20` and `0x22` start with
  `u32le slot_ttl_ms`, its ui idle TTL, which is how long it keeps the slot; the `0x21` reply and every error answer carry none)
  plus 2 s of watchdog slack; the selector spelling does not change it. An answer without a TTL falls back to the TTL the call asked
  for, else the longest one any live entry of the server has, else 120 s. `ui release` removes its own spelling's file; a probe that finds no
  socket removes the asking spelling's file only (an entry another spelling of the same device wrote stays until it expires). Expired
  files are deleted when met, unless the file changed since it was read (best effort).
- **Served** (plain mode, not `--via stock`): exactly `uiautomator dump`, `uiautomator dump <path>` and
  `uiautomator dump /dev/tty`, as `shell` or `exec-out`. The path is absolute with only `A-Za-z0-9._/+-`, no empty, `.`
  or `..` segment (so no `//`, `/./`), no trailing `/`, and is not `/dev`, `/proc`, `/sys` or under them (only exactly
  `/dev/tty` is the tty form). `shell` is served only when its stdin is a terminal or `/dev/null` (stock's `shell` forwards
  stdin to the command; adb2 never reads it): a piped or file stdin releases and runs stock. The helper writes the file itself with the
  platform's dumper (op `0x22`) and refuses (`not_servable`) a last component that is a link or not a regular file, and a parent that
  resolves into /proc, /dev or /sys, checking again after the idle wait; the client then releases and runs stock. The file, its
  owner and mode (the helper runs with the shell's umask: 666 under /data/local/tmp) and the swallowed-write-error behaviour are stock's.
  Output is stock's bytes: stdout `UI hierchary dumped to: <path>` (typo kept; default path `/sdcard/window_dump.xml`), exit status 0;
  `/dev/tty` prints only that line under `shell` (no pty, the XML is lost) and the XML followed by it under `exec-out`. A screen that
  never idles gives stock's `ERROR: could not get idle state.` (stderr under `shell`, the stdout stream under `exec-out`, status 0, the file untouched).
- **Released first, then run unchanged:** any other command that names `uiautomator` (`--compressed`, `--windows`, `events`, `runtest`,
  `sh -c ...`, a relative path, shell flags, `--json`), a `shell` with no command, a stdin that is not a terminal or `/dev/null`, and a
  served dump that fails (no root, `not_servable`, a helper error, a foreign owner, a timeout). A failed release keeps the marker
  and logs `ui-release-failed`.
- **Not covered, limits:** an older adb2's helper (or any helper with no marker entry) together with a no-command `shell` whose stdin
  carries `uiautomator` lines: only the marker gates that form, so nothing is released and the line is killed (**workaround: `adb2 ui release`**);
  `am instrument`, Appium and other UiAutomation clients; a helper another host started; on-device scripts
  (`sh script.sh`) and commands whose text hides the word (`ui""automator`): they still get 137 while our helper is live, until
  `adb2 ui release` or the ui idle TTL (**workaround: `adb2 ui release`**); a helper at its 16-connection limit (the handshake
  answers busy: no release is possible, stock runs and is killed until a connection frees; pathological, no retry); a link planted by
  the same shell user inside the dumper's own open of the path after the second check.
- `--via stock` is the pure passthrough: no marker lookup, no release. Routes in `ADB2_VIA_LOG`: `ui-helper` (served), `ui-release`
  (released first, followed by the line of the route that then ran), `ui-release-failed` (the release was not answered; the line of the route that
  then ran follows).
