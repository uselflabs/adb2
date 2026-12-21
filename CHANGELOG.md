# Changelog

## Unreleased

- New: `adb2 screenshot [-o FILE]` (#74, PR 1 of 2). Runs `screencap | adb2-agent encode png-fast` in one `shell,v2` call and writes a PNG that is pixel-identical to stock's `screencap -p` (emulator: home 4.50x, Settings 1.51x, cold agent push 191 ms, [bench/results/screenshot-fast/20261221-220102-emu](bench/results/screenshot-fast/20261221-220102-emu); USB not measured by this PR). New agent mode `adb2-agent encode png-fast` (raw `screencap` on stdin, PNG on stdout; exits 2/3/4 and writes nothing on a short or long frame, an unverified format or an I/O error). Falls back to stock `exec-out screencap -p` with `fallback_reason` when shell v2, the agent, the ABI, the frame format or the arguments (`-d`, a path) are not covered. `--json` needs `-o`. Plain `exec-out screencap -p` is untouched (stock's bytes). Contract: `docs/agents/cli-contract.md`.
- New: `--idle-timeout <s>` (global option, `0` = off), a no-progress limit on open native `exec-out` / `shell` streams, re-armed on every read. `--json` now has a **60 s default** idle limit (a hung stream ends as `error.kind` `timeout`, status 30, with `phase: "stream"`, `idle_ms`, `bytes_received` and the partial output); plain mode keeps stock's wait-forever unless the flag is given (then `adb2: timed out: no data for <s> s`, exit 124). Never hands over to stock mid-stream. `shell` stdin writes count as progress. An explicit limit on any route that cannot enforce it (stock-routed commands, `devices`, `agent *`, `serve`) is a usage error; `0` is accepted everywhere. **Behaviour change:** a `--json` call whose command is silent for more than 60 s is now cut at 60 s, even with a longer `--timeout`; pass `--idle-timeout 0` (or a larger value) to keep the old wait. Contract: `docs/agents/cli-contract.md` (#124).
- Fix: `--json` envelopes of host-only ops (`version`, `--version`, `help`, `--help`, `/?`, `devices`, `start-server`, `kill-server`, `connect`, `disconnect`, `pair`, `mdns`, `keygen`, `pubkey`, `host-features`, `server-status`, `inc-server`, `reconnect offline`, `forward --list`, and a run with no command) no longer carry `serial` when `-s` or `ANDROID_SERIAL` is set, since they select no device. Ops that select a device keep it. `schema` stays 1 (#144).

## v0.1.0-alpha.2 (2026-12-21)

- `--json version` and `help --json` report adb2's own version and the stock adb they use: `adb2:{version,git,agents,stock:{path,via}}` (#100).
- Stock adb is found in SDK locations when it is not on PATH: env, then PATH, then `ANDROID_HOME`, then `ANDROID_SDK_ROOT`, then the per-OS default (#105).
- Resident adb2-agent on `localabstract:` with authenticated sessions, an idle TTL and a background start (#59).
- The device helper is 16 KB page aligned, checked in CI; a helper crash names its signal (#104).
- JSON: a device-selection failure that stock serves for shell/exec-out/exec-in is classified the same cold and warm (#91).
- `agent getprop --json` no longer repeats `fallback_reason`.
- A bad `--via` together with `--adb2-version` is a usage error (exit 2), not a version (#130).
- `--json devices` now always asks the server for `host:devices-l` (with or without `-l`): `info` carries `product`, `model`, `device`, `transport_id` and `usb`, and `raw` / `raw_b64` is always the long form. Callers that compared `raw` with plain `adb devices` output must compare with `adb devices -l` (#99). Plain `devices` and `devices -l` are unchanged.
- The long-form parser splits on the state word and the `product:` / `model:` / `device:` / `transport_id:` keys, so serials and values with spaces and a bare macOS devpath parse correctly.
