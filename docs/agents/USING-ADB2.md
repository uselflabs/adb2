# Using adb2 (guide for AI agents)

adb2 is a Rust drop-in for Google's `adb`. It runs a few commands itself (`shell`, `exec-out`, `devices`), runs everything else through the real `adb`, and adds a JSON mode and a warm JSON-RPC session. Read this top to bottom once.
Authoritative contract: [cli-contract.md](cli-contract.md). Session wire protocol: [../agent-protocol.md](../agent-protocol.md). Status: pre-alpha. Prebuilt binaries: [Install](#install-prebuilt-release). Or build from source (`cargo build --release -p adb2-cli`, binary `target/release/adb2`).

Provenance of the examples below: **real** = copied from the release binary on 2026-12-21 against a private adb server; **shape** = the exact field layout from `crates/adb2-cli/src/rpc.rs` and its unit tests, with placeholder values; **contract** = copied from cli-contract.md, which records real runs. Nothing here is invented output.

## Install (prebuilt release)

Pick the archive for your host from the [releases page](https://github.com/USelfLabs/adb2/releases): `adb2-<tag>-x86_64-unknown-linux-musl.tar.gz` (Linux and WSL2, static, runs on any glibc), `aarch64-unknown-linux-musl`, `aarch64-apple-darwin`, `x86_64-apple-darwin`, or `x86_64-pc-windows-msvc.zip`. Each archive holds `adb2` plus the Android device helpers `adb2-agent-aarch64-linux-android` and `adb2-agent-x86_64-linux-android`. adb2 looks for the helpers next to its own binary (or in `$ADB2_AGENT_DIR`), so keep the folder together.

```sh
tag=v0.1.0-alpha.3; t=x86_64-unknown-linux-musl          # change both to what you need
base=https://github.com/USelfLabs/adb2/releases/download/$tag
curl -fLO $base/adb2-$tag-$t.tar.gz -O $base/SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing                # macOS: shasum -a 256 -c SHA256SUMS --ignore-missing
mkdir -p ~/.local/share ~/.local/bin && tar xzf adb2-$tag-$t.tar.gz -C ~/.local/share
chmod +x ~/.local/share/adb2-$tag-$t/adb2*             # tar keeps the bit; this is belt and braces
ln -sf ~/.local/share/adb2-$tag-$t/adb2 ~/.local/bin/adb2   # ~/.local/bin must be on PATH
adb2 --adb2-version                                     # prints `adb2 0.1.0-alpha.3 (v0.1.0-alpha.3)` for a release build; quote it in bug reports
adb2 --json --adb2-version                              # same, as {"adb2":{"version","git","target"}}
```

Run it as `adb2`, **next to** stock `adb`. Do not put it on `PATH` as `adb` and do not replace your adb: adb2 finds the real adb itself (`$ADB2_STOCK_ADB`, else the first `adb` on `PATH` that is not adb2, else the SDK's `platform-tools/adb`: `$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, `~/Library/Android/sdk` on macOS, `~/Android/Sdk` on Linux, `%LOCALAPPDATA%\Android\Sdk` on Windows; so a non-interactive shell that lacks your `.zshrc` PATH still works) and hands it everything it does not implement. `adb2 --version` and `adb2 version` print stock's text, on purpose (plain mode is byte-identical to stock); `--adb2-version` is adb2's own.

**Detect adb2 (not stock):** run `adb2 --adb2-version`: exit 0 and one line starting `adb2 `. Or read JSON: `adb2 --json version` has an `adb2` object (`version`, `git`, `agents`, `stock: {path, via}`, the stock adb that ran) next to stock's `stdout`, and `adb2 help --json` has `adb2_version`. A stock adb has none of these (`--adb2-version` is an unknown option there).

Roll back: delete the symlink, the folder and the downloads (`rm ~/.local/bin/adb2; rm -r ~/.local/share/adb2-*; rm -f adb2-v*.tar.gz SHA256SUMS`). Stock adb was never changed. On a device, adb2 deploys its helper to `/data/local/tmp/adb2-agent-<first 12 hex of its sha256>`: the name is content-addressed, so a new release adds a new file and the old ones stay. Clean up with `adb shell 'rm -f /data/local/tmp/adb2-agent-*'` (any running helper is replaced on the next call).

macOS: a binary downloaded with a browser carries the quarantine flag and Gatekeeper may refuse it; `xattr -dr com.apple.quarantine ~/.local/share/adb2-*` clears it. (Unverified: the CI binaries are not signed or notarized and this was not tried on a Mac with a browser download; `curl` downloads are not quarantined.)

### Trying adb2 on WSL2

Setup of the LeziBook machine: adb (platform-tools 37) runs **inside** WSL2 Linux, so the server is a local one and `ADB_SERVER_SOCKET` is not needed. Use the `x86_64-unknown-linux-musl` archive. Give your trials a private server so you do not disturb a running one: `export ANDROID_ADB_SERVER_PORT=5139` (any 5130-5199), then `adb2 --json devices` and `adb2 --json shell getprop ro.build.version.release`. Keep the platform-tools version of adb2's stock adb and of any server you talk to the same: a client of a different version kills the server it connects to (see [hosts.md](../hosts.md#wsl2)). If your adb server is on the Windows side instead, follow the `ADB_SERVER_SOCKET=tcp:<windows-host>:5037` steps in [hosts.md](../hosts.md#wsl2). Whether a USB phone is visible inside WSL2 depends on your WSL2 USB setup, not on adb2. Verified on one WSL2 machine (2026-12-21, `v0.1.0-alpha.2`, `x86_64-unknown-linux-musl`, stock adb 1.0.41 / platform-tools 37.0.3, local server inside WSL2, a Samsung A32 over USB). The SHA256 matched, and install, `--adb2-version` and `--json shell` worked first try [M, reported by that machine's session]. The Windows-side `ADB_SERVER_SOCKET` setup is still unverified.

## Faster install of a changed Flutter debug APK (opt-in)

An incremental install sends the APK in blocks as the device asks for them. Stock does it by itself when `<apk>.idsig` sits beside the APK; Gradle can write that file, but leaves it in another folder than the APK Flutter installs. What was measured with stock's own incremental mode, on one phone with n=3 and so not a published claim, is in [install-fast.md](../research/install-fast.md). adb2's own route has been tried on an emulator only, not on a phone.

First, once per project, in `android/app/build.gradle.kts`:

```kotlin
android {
    signingConfigs { getByName("debug") { enableV4Signing = true } }
}
```

**Know before you turn it on:** Play Protect skips its pre-install scan for incremental installs (Android notifies the verifier afterwards instead). This holds for both routes below.

### With adb2

It checks that the `.idsig` really belongs to the APK (stock does not), then hands stock a folder with both.

```sh
# Flutter runs <sdk>/cmdline-tools/adb if it is there, else <sdk>/platform-tools/adb (Flutter 3.47.7).
# A link there puts adb2 in front without touching the real adb.
sdk=$HOME/Library/Android/sdk            # Linux: $HOME/Android/Sdk
mkdir -p "$sdk/cmdline-tools"
ln -s "$(command -v adb2)" "$sdk/cmdline-tools/adb"
export ADB2_STOCK_ADB="$sdk/platform-tools/adb"
export ADB2_INSTALL_INCREMENTAL=1        # exactly 1; set it where `flutter run` / `flutter test` runs
```

Every adb call Flutter makes then goes through adb2, not only `install`. IDEs need the two variables in their own environment.

- **Covers:** `install` of one APK with `-r`, `-t`, `-d`, `-g` and the like, from `outputs/flutter-apk/` or with its `.idsig` beside it. Splits, AAB and `install-multiple` are not covered.
- **When it cannot:** stock runs on your own arguments and adb2 prints `adb2: no .idsig added or verified: <reason>` on stderr. Stock may still use an `.idsig` that is beside the APK.
- **Turn it off:** unset `ADB2_INSTALL_INCREMENTAL`; to remove adb2 from Flutter's path, delete the link. To stop stock's incremental mode altogether, also on the Gradle-only route, set `ADB_INSTALL_DEFAULT_INCREMENTAL=0`.
- Details and limits: [cli-contract.md](cli-contract.md) "`ADB2_INSTALL_INCREMENTAL`".

### Without adb2: a Gradle step only

Copy the signature beside the APK, and stock goes incremental by itself. Also in `android/app/build.gradle.kts` (checked with Flutter 3.47.7 and Android Gradle plugin 9.1.0, no flavors: the two files arrive, and both disappear when v4 signing is turned off):

```kotlin
tasks.matching { it.name == "assembleDebug" }.configureEach {
    val signature = layout.buildDirectory.file("outputs/apk/debug/app-debug.apk.idsig")
    val beside = layout.buildDirectory.file("outputs/flutter-apk/app-debug.apk.idsig")
    doLast {
        val target = beside.get().asFile
        target.delete()
        signature.get().asFile.takeIf { it.exists() }?.copyTo(target)
    }
}
```

**Warning:** stock checks only that the signature's size fits the APK's. An `.idsig` left over from another build of the same size passes that check and is sent. Delete `app-debug.apk.idsig` if you remove this step.

## Which entry point

| You want | Use | Why |
|---|---|---|
| One command, once | `adb2 --json <cmd>` | One envelope on stdout, typed exit code. |
| Many calls on one device, or polling | `adb2 serve --stdio` | One warm process: no spawn per call; `devices` is a cache lookup (5 microseconds [M]); property reads go through an on-device agent. |
| A command adb2 does not implement | the same `adb2 --json <cmd>` | It runs stock adb for you (`via: "stock-adb"`). You never need to choose. |
| Large or binary output (screenshot, pull) | `adb2 exec-out ... > file`, no `--json` | JSON mode holds output in memory (32 MiB cap by default). |
| A stream (`logcat`, `track-devices`, `wait-for-*`) | plain mode with `--timeout <ms>` (exit 124 when it runs out), or a bounded form | `--json` refuses them (exit 2), also with `--timeout`; the exception is `wait-for-*`, which `--json --timeout <ms>` runs and ends as a typed timeout (status 30). |
| Any command that might hang (`install`, `shell` on a wedged device) | `adb2 --timeout <ms> [--json] <cmd>` | Bounds the whole run; JSON: kind `timeout`, status 30, partial output kept. See below. |

A cold one-shot `serve` read is slower than stock (0.67x emulator, 0.36x USB [M], [audit](../../bench/results/perf-audit-pr24/AUDIT.md)). Use `serve` only when you will make more than two or three calls.

## Invocation rules (CLI)

1. `--json` is a **global** option and goes before the subcommand: `adb2 --json shell ls`. After the subcommand it belongs to the device command (`adb2 --json shell echo --json` runs `echo --json`).
2. `ADB2_JSON=1` (exactly `1`) turns JSON mode on for the whole session. It is **ignored when adb2 runs as `adb` or `adb.exe`** (argv[0]), so tools that parse stock text keep working. An explicit `--json` always works. A shell shim named `adb` that execs adb2 under another name is not covered.
3. Without `--json`, stdout, stderr and exit status are byte-identical to stock adb. Do not parse plain mode as JSON.
4. Pass `-s <serial>` (or set `ANDROID_SERIAL`) whenever more than one device may be attached; otherwise you get status 11.
5. Port and server selection follow stock: `ANDROID_ADB_SERVER_PORT`, `ADB_SERVER_SOCKET`. Use a port of your own for isolated work. Stock adb is found via `ADB2_STOCK_ADB`, else the first `adb` on `PATH` that is not adb2, else the SDK locations above (the error `stock adb not found; tried ...` lists every path tried).
6. Nothing is interactive. Do not rely on a prompt.

## The envelope (`schema` 1)

One line on stdout, stderr empty. Read `status` first, then `ok`. Fields: `schema`, `op`, `ok`, `via` (`native` or `stock-adb`; absent when nothing ran), `serial`, `transport_id`, `exit_code` (the command's own code; present only if a command ran), `error {kind, message}`, `truncated`, `status` (adb2's exit code), `duration_ms`, `stdout`, `stderr`, and for `devices` a `devices` list.

**`_b64` rule.** `stdout` and `stderr` are JSON strings when the bytes are valid UTF-8. Otherwise the text field is absent and `stdout_b64` / `stderr_b64` holds standard padded base64 of the exact bytes. Always check for the `_b64` key. The same rule holds in `serve`.

Success, native, with output (contract):
```
{"schema":1,"op":"shell","ok":false,"via":"native","serial":"emulator-5574","exit_code":7,"transport_id":1,"stdout":"out\n","stderr":"err\n","status":20,"duration_ms":10}
```
(`ok` is false because the device command exited 7; `status` 20 means "ran and failed".)

Device not found (real):
```
$ adb2 --json -s nosuch exec-out true
{"schema":1,"op":"exec-out","ok":false,"via":"native","serial":"nosuch","error":{"kind":"device_not_found","message":"device 'nosuch' not found"},"status":10,"duration_ms":0}
```

Native `devices` (real; the list comes from the adb server). In JSON mode it always asks for the long form (`host:devices-l`), so `info` has `product`, `model`, `device` and `transport_id` (plus `usb` for USB devices) with or without `-l`, and `raw` is the long-form text. Plain `devices` / `devices -l` are unchanged and byte-identical to stock:
```
{"schema":1,"op":"devices","ok":true,"via":"native","devices":[{"serial":"emulator-5578","state":"device","info":{"product":"sdk_gphone64_arm64","model":"sdk_gphone64_arm64","device":"emu64a","transport_id":1}}],"raw":"emulator-5578          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1\n","status":0,"duration_ms":1}
```

Passthrough (real): the stock output is captured in `stdout` / `stderr`, stock's code is `exit_code`.
```
$ adb2 --json get-state
{"schema":1,"op":"get-state","ok":true,"via":"stock-adb","exit_code":0,"stdout":"device\n","stderr":"","status":0,"duration_ms":13}
```
If the adb server was not running, stock starts it and its banner lands in `stderr`, and a native op is served by stock that time (`via: "stock-adb"`). The next call is native.

Refused (real). Nothing ran; `via` is absent:
```
$ adb2 --json logcat
{"schema":1,"op":"logcat","ok":false,"error":{"kind":"usage","message":"'logcat' is a logcat that follows the log; --json refuses it, with or without --timeout: run it without --json, or use a bounded form (docs/agents/cli-contract.md)"},"status":2,"duration_ms":0}
```

## Exit codes (JSON mode only; plain mode keeps stock's)

| `status` | `error.kind` | Meaning | What to do |
|---|---|---|---|
| 0 | | command exited 0 | |
| 2 | `usage` | refused, nothing ran | use a bounded form or plain mode |
| 10 | `no_device`, `device_not_found` | no such device | check `devices`, fix `-s` |
| 11 | `multiple_devices` | ambiguous | pass `-s` |
| 12 | `unauthorized` | device has not accepted this host's key | accept on the device |
| 13 | `offline` | offline, connecting or authorizing | retry later, bounded |
| 14 | `server`, `protocol`, `stock_adb`, `output_limit` | host-side failure; stream broke; stock adb missing; output over the cap (`truncated: true`) | retry once at most; for big output use plain mode |
| 20 | none | the command ran and exited non-zero; code in `exit_code` | read `exit_code`, `stderr` |
| 30 | `timeout` | `--timeout <ms>` ran out (`message`: `timed out after <ms> ms`; partial `stdout`/`stderr` kept, `truncated: true`), or connect / a setup reply took over 5 s | the command may still be running on the device: check before repeating it |
| 128+n | `interrupted` | adb2 got signal n during a passthrough run | |

A device `exit 255` is still 20. Failures printed by stock in a passthrough run that name a device-selection problem get the same kind and status as a native failure.

## Discover what adb2 can do: `adb2 help --json`

One call, no server needed, at most 13 KiB (a smaller tiered index is planned, #173): every command and helper with its `args`, default `route` (`native`, `agent` or `stock`), accepted `--via` values, the saved benchmark that justifies a non-stock default (`evidence`), JSON exit statuses, an example, whether it changes the device, and its `stock` recipe; plus the global options and the exit-code table. `adb2 --json help` is the same. Plain `adb2 help` (no `--json`) is stock's usage text. The `*` row stands for every other adb command, which runs through stock.

```
$ adb2 help --json        # abridged: `...` marks omitted rows and fields
{"schema":1,"op":"help","ok":true,"via":"native","help_schema":1,"global_options":"...","commands":[{"name":"shell","route":"native","via":["auto","native","stock"],"evidence":"bench/results/adb2-native-shell/20261220-193351","stock":"adb -s SERIAL shell <command...>",...},...],"exit_codes":[{"status":0,"meaning":"ok"},...],"status":0,"duration_ms":0}
```

## Choose the path: `--via`

A global option before the command, like `--json` (after the command it is the command's own argument): `--via auto|native|agent|stock`. `auto` (default) is the route table. `stock` runs the written stock recipe (`adb2 --via stock agent getprop a b` runs `adb shell 'getprop a; getprop b'`); in JSON mode the envelope says `via: "stock-adb"` and `fallback_reason: "--via stock"`. `native` never falls back: a command with no native path is a usage error (status 2), and a native attempt that fails before anything ran is `server` (status 14) in JSON, exit 1 plain, not a silent stock run. `agent` is accepted by `serve` and `agent getprop`. `agent getprop` is a one-shot. Its default (`--via auto`) is a resident daemon **when one already answers**: with `-s SERIAL` and a daemon from `adb2 -s SERIAL agent up`, adb2 only connects to it (one `localabstract:` open and one frame, no process start on the device); in every other case (no `-s`, no daemon recorded, the daemon gone, any transport trouble before anything ran) it silently runs the stock recipe `adb shell 'getprop A; getprop B'`, and in JSON mode says so (`via: "stock-adb"`, `fallback_reason`). A default call never starts a daemon (ADR-0004 §4): `agent up` does, or `--via agent`, which with no daemon takes shell v2 (`via: native`, `fallback_reason` says why) and starts one in the background for the next call (`ADB2_RESIDENT=off|connect|auto` overrides; `off` disables the default hit too). A cold agent start from a one-shot is slower than stock (0.36-0.67x [M], perf-audit-pr24), which is why the default never pays for it. Measured, same session as stock: see the PR for #59 and `bench/results/getprop-resident/` (resident hit: 0.224x of stock on the emulator (4.30 vs 18.96 ms, worst round 0.233), 0.141x back to back on a USB phone (6.51 vs 45.44 ms, worst 0.161; 0.162 with stock and adb2 interleaved call by call, perf audit), as a ratio of stock time, lower is faster; no resident hit, which costs the passthrough overhead tracked by #28: 1.12-1.15x on the emulator, 1.05-1.11x on the phone). Plain output of the default route is stock's: values on stdout (raw bytes, one per line), nothing on stderr, hit or fallback; `--json` says `via`. Only an explicit `--via agent` prints `via: agent` on stderr. A miss whose socket is gone (the daemon timed out or the device rebooted) drops its record, so the next call is a plain no-record miss. `agent up|down|status` manage the daemon (`--json` fields `running`, `started`, `stopped`, `reason`). `--json` returns the same envelope on both routes (the stock recipe's output is parsed into it; `via` is `stock-adb`, `agent` or `native`; `fallback_reason` is present when the fast path was not used, including the default-stock case) (`op: "agent getprop"`, `values` object, typed statuses) and `--timeout` bounds setup and request (plain exit 124, JSON status 30). Names must be init-legal (`A-Za-z0-9._-@:`, no leading `-`), else usage. A repeated `--via` or `--timeout` is a usage error. A command that has no such path, or a bad value, is a usage error. `--via` is removed before stock sees the arguments.

## `adb2 serve --stdio`: JSON-RPC 2.0, one request per line

- Global options go **before** `serve`, like for every command: `adb2 -s X serve --stdio`, `adb2 --json -P 5146 serve --stdio`, `-H`, `-P`, `-L`, `ADB_SERVER_SOCKET`, `ANDROID_ADB_SERVER_PORT` choose the adb server; `-s`, `-t`, `-d`, `-e` (or `ANDROID_SERIAL`) choose the default device; `--timeout <ms>` is the default per-request deadline (a request's `timeout_ms` overrides it; `ADB2_TIMEOUT_MS` does not set it, a session is not a bounded plan). The older spelling `adb2 serve --stdio -s SER` (also `-t N`, `-d`, `-e`) still works; it may repeat a device option given in front of the command but not contradict it (usage, exit 2), and any other extra argument is a usage error. A prefix stock itself refuses (`server`, `nodaemon`, `--one-device`...) in front of `serve`/`agent` is a usage error too. `serve` and `agent` are never handed to stock; a bad form is a usage error (exit 2). `--json` has no effect on `serve`, which always speaks JSON-RPC. `rpc.discover` returns the same command list as `adb2 help --json`.
- Send one JSON object per line on stdin; read one line per reply on stdout (replies arrive in order). A request with no `id` is a notification: it runs, no reply.
- `serve` has **no stock passthrough**. An unknown method is `-32601`. It has its own `via` values: `agent` or `shell-v2` (the CLI's are `native` / `stock-adb`), and its exit field is `exit`, not `exit_code`.
- Per request: `params.serial` (else the default, else the only device), `params.timeout_ms` (default 30000), `params.max_output_bytes` (default 8 MiB per stream).

| Method | Params | Result | Route |
|---|---|---|---|
| `ping` | none | `"pong"` | host only |
| `devices` | none | bare array `[{"serial","state"}]` | track-devices cache; direct query if the tracker is down; error, never a stale list |
| `shell` | `command` | exec result | always shell v2, same as stock, never the agent |
| `getprop` / `agent.getprop` | `name`, or `names` (array) | `{value,via}` or `{values,via}` | agent, else shell v2 |
| `info` | none | `{info,via}` (the CLI's `info` object) | one shell-v2 call, never the agent |
| `settings.get` | `ns` (`system`/`secure`/`global`), `keys` (array) | `{ok,values,errors?,via}`; `null` = unset, a failed key is `null` and in `errors` | one shell-v2 call |
| `settings.put` | `ns`, `values` (object key -> string) | `{ok,results:[{key,value,ok}],via}`; `ok` needs a matching read-back | one shell-v2 call, never retried; `values` is a JSON object, so the puts run in key order (not request order) and a key repeated in the text keeps its last value (the CLI rejects duplicates) |
| `wait.boot` | `interval_ms?`, `timeout_ms?` | `{ok,boot_completed,waited_ms,polls,interval_ms,via}`; timeout is error `-32001` with `data{exit_code:30,waited_ms,polls,last}` | one shell-v2 stream, device-side loop; keeps waiting (100 ms retry) while the device is absent or offline; a device loop that died early is `-32000` with `data.exit_code`; default timeout 180 s |
| `wait.log` | `regex`, `tag?`, `interval_ms?`, `timeout_ms?` | `{ok,line,tag,message,since,waited_ms,polls,interval_ms,via}`; timeout `-32001` as `wait.boot`; logcat non-zero or a device loop that died early: `-32000` with `data.exit_code` | one shell-v2 stream, `logcat -d` loop on the device; `tag: adbd` is refused (-32602); default timeout 60 s |
| `ready` | `min_free_mb?`, `unlocked?`, `interval_ms?`, `timeout_ms?` | `{ok,boot_completed,package_manager,data_free_mb,min_free_mb,keyguard_locked,waited_ms,polls,interval_ms,via}`; at the deadline with free space the only unmet condition (under the minimum): `-32000`, `data{kind:"data_free_below_min",exit_code:20,last,...}`; other timeouts `-32001` | one shell-v2 stream, four probes per round; waits for an absent device like `wait.boot`; default timeout 180 s |
| `wait.gone` | `package`, `interval_ms?`, `timeout_ms?` | `{ok,pids,waited_ms,polls,interval_ms,via}`; `pidof` failing: `-32000` with `data.exit_code` | one shell-v2 stream, `pidof` loop; default timeout 30 s |
| `wait.activity` | `activity`, `interval_ms?`, `timeout_ms?` | `{ok,activity,wanted,waited_ms,polls,interval_ms,via}` | one shell-v2 stream; default timeout 30 s |
| `wait.cool` | `max_temp?` (default 35.0), `interval_ms?`, `timeout_ms?` | `{ok,battery_c,skin_c,thermal_status,max_temp,waited_ms,polls,interval_ms,via}` | one shell-v2 stream; default timeout 900 s |
| `agent.exec` | `argv` (non-empty array) | exec result | agent, else shell v2 with each argument quoted as data |
| `agent.stat` | `path` | `{mode,size,mtime,via}` | agent, else `stat` |
| `agent.read_file` | `path` | `{text or data_b64, len, via}` | agent (max 1 MiB), else `cat` |

Exec result: `{exit, stdout|stdout_b64, stderr|stderr_b64, stdout_len, stderr_len, truncated, via}`. `exit` is `null` when output went past `max_output_bytes` and adb2 closed the stream (the real code is unknown, the command may have been killed). Arrays of property values use `values` with `null` entries and `values_b64` at the same index for non-UTF-8 values. NUL bytes in any parameter are `-32602`.

`via: "shell-v2"` after you called an `agent.*` method means the agent could not serve it and nothing had run; the reply then carries `fallback_reason` (for example "agent not used: adbd runs as root"). The agent is also skipped on devices without `sha256sum` or `stat`.

Real exchanges (no device needed):
```
> {"jsonrpc":"2.0","id":1,"method":"ping"}
< {"id":1,"jsonrpc":"2.0","result":"pong"}
> {"jsonrpc":"2.0","id":2,"method":"devices"}
< {"id":2,"jsonrpc":"2.0","result":[{"serial":"emulator-5576","state":"device"}]}
> {"jsonrpc":"2.0","id":3,"method":"nope"}
< {"error":{"code":-32601,"message":"unknown method nope"},"id":3,"jsonrpc":"2.0"}
> garbage
< {"error":{"code":-32700,"message":"parse error"},"id":null,"jsonrpc":"2.0"}
> {"jsonrpc":"2.0","id":4,"method":"agent.getprop","params":{"name":"bad name"}}
< {"error":{"code":-32602,"message":"bad property name"},"id":4,"jsonrpc":"2.0"}
> {"jsonrpc":"2.0","id":5,"method":"shell","params":{"serial":"emulator-5554","command":"true","timeout_ms":1500}}
< {"error":{"code":-32000,"message":"device 'emulator-5554' not found"},"id":5,"jsonrpc":"2.0"}
```
A device-backed success from a saved spike run (real, `bench/results/spike-m1m2/emulator-20261220-233443/log.txt`):
```
> {"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"name":"<property>"}}
< {"id":1,"jsonrpc":"2.0","result":{"value":"true","via":"agent"}}
```
Shapes (from `rpc.rs` tests; values are placeholders):
```
shell / agent.exec ok : {"result":{"exit":0,"stdout":"…","stderr":"","stdout_len":N,"stderr_len":0,"truncated":false,"via":"shell-v2"}}
batch getprop         : {"result":{"values":["a","b"],"via":"agent"}}
fallback              : {"result":{"value":"…","via":"shell-v2","fallback_reason":"…"}}
timeout               : {"error":{"code":-32001,"message":"timeout","data":{"exit_code":30,"kind":"timeout","detail":"…"}}}
stale adb server      : {"error":{"code":-32002,"message":"adb server version N doesn't match this client (M)","data":{"kind":"server_version"}}}
```
Error codes: `-32700` parse, `-32600` bad request, `-32601` unknown method, `-32602` bad params, `-32000` device or server failure (message says which), `-32001` deadline passed (`data.exit_code` 30), `-32002` adb server of another protocol version.

**Never twice.** If a request may already have started on the device (a timeout or a broken stream after the command was sent), serve returns the error and does not retry it another way. Retry yourself only if the operation is safe to repeat. Requests that provably did not run fall back to shell v2 and say so.

## Guarantees

- Plain mode is byte-identical to stock adb for what adb2 implements (differential suites with `cmp`, see README). The intended differences are listed in [compat-exceptions.md](compat-exceptions.md).
- adb2 never runs a device command a second time through another path.
- Every wait is bounded, with the gaps under "Known limits".
- A value that is not UTF-8 is never returned as lossy text.

## Known limits (pre-alpha)

- **`--timeout <ms>` bounds adb2's side, not the device's.** It is a global option before the subcommand (`adb2 --timeout 5000 shell ...`, or `ADB2_TIMEOUT_MS=5000`, ignored under the name `adb` and for interactive or unbounded plans such as `shell` on a terminal, following `logcat` or `track-devices`; piped `shell` and `wait-for-*` are bounded by it), 1 to 4294967295 ms, counted from process start over the whole run: setup, the stream, a stock run. When it runs out adb2 closes the stream (or stops stock: SIGTERM, a kill 500 ms later) and stops waiting. A command already started on the device is not cancelled and may still be running; adb2 never retries it through stock. JSON mode: kind `timeout`, status 30, partial output kept. Plain mode: `adb2: timed out after <ms> ms` on stderr, exit 124 (a plain-mode addition only when you pass the flag, [compat-exceptions.md](compat-exceptions.md) section 2). Without the flag nothing changes: once a command is sent adb2 waits like stock. With the flag, a plain run that goes to stock is a child process instead of a replaced one (stock's exit status, or its fatal signal, is passed on). A wedged-device latch (fail fast after one timeout) is not built yet ([#47](https://github.com/uselflabs/adb2/issues/47)); `--json` with `--timeout` for `wait-for-*` shipped with `ready` (#35); for `logcat` it is [#48](https://github.com/uselflabs/adb2/issues/48).
- Cold start: a new process that starts the agent is slower than a stock one-shot. First use on a device also deploys the agent (about 77 ms emulator, 493 ms USB [M]).
- Native commands are `shell`, `exec-out`, `devices`. Everything else is stock speed (about 1.0x [M]).
- `pm list packages` over USB measured 0.85x (slower than stock) in the saved run; prefer stock timing there until fixed. See the table in `site/index.html` or README.
- On a device whose adbd runs as root, the agent is not used (requests fall back to shell v2). Hosts: [../hosts.md](../hosts.md).
- Plan, targets and phases: [../PLAN.md](../PLAN.md). Targets there are [E] estimates, not results.

## `info` and `settings get|put` (one call instead of 13 or N)

`adb2 -s SERIAL --json info` returns model, sdk, release, abi, locale, screen size and density, battery, foreground activity, IME, uptime and free `/data` in one envelope (`info` object; a failed piece is `null`). `adb2 -s SERIAL --json settings get global adb_enabled other_key` returns `values` (`null` = unset); `settings put global key=value ...` sets and reads back (`results[].ok`, status 20 when a read-back differs). Namespaces are `system`, `secure`, `global`. The stock recipe they replace is one `adb shell -n '<command>'` per fact (13 for `info`), and the default route is native: the same commands in one shell call (measured on an emulator and a USB phone: `info` 4.7x and 2.3x, `settings get` 1.8x and 1.15x, [bench/results/adb2-info-settings](../../bench/results/adb2-info-settings)). `--via stock` runs the stock recipe (`fallback_reason: "--via stock"`); the default falls back to it, with `fallback_reason`, when native declines the global arguments or could not start anything on the device (next sentences). Save and restore of settings is [#63](https://github.com/uselflabs/adb2/issues/63). The default runs the stock recipe, with `fallback_reason`, when native could not start anything on the device (server down, server of another version, no `shell_v2`, a setup timeout inside a longer `--timeout`); with `--json` and no `--timeout` a stalled setup is status 30 `via: native`, not a stock run; once the command went out nothing is run a second time, and `via` always names the route that ran. In plain mode a `settings get` where one key failed still prints the other values (the failed key's line is empty) and exits 1. Contract: [cli-contract.md](cli-contract.md) "`info` and `settings get|put`". Listed in `help --json`, and available in a session as `info`, `settings.get`, `settings.put` (below).

## `wait boot` and `wait log` (read-only waits)

`adb2 --json -s SERIAL --timeout 120000 wait boot` ends when `sys.boot_completed` is `1`. `adb2 --json -s SERIAL wait log '<regex>' [--tag TAG]` ends on the first matching line logged after the call (older lines never match) and returns `line`, `tag`, `message`, `since`. Both report `waited_ms` (start of the wait to the verdict, device-absent retries included, the same on both routes), `polls` (device rounds plus setup attempts that found no device) and `interval_ms` (`--interval-ms N`, at least 50; global options such as `--timeout` go before `wait`). A timeout is status 30 (plain mode: 124) with `last`, the fields of the last round. `wait log` never matches lines of the `adbd` tag and refuses `--tag adbd` (status 2): adbd logs every command it is asked to run, a poll included, so a wait on that tag would match its own polls. A regex logcat rejects makes logcat abort: status 20, `exit_code` 134. Boot keeps waiting while the device is absent or offline; `unauthorized` and `multiple_devices` end it at once. Right after `adb2 reboot` the old boot may still read `1`: wait for the device to go away first. The default route is the stock poll recipe (`fallback_reason` says so); `--via native` runs one shell-v2 stream with the same probes in a loop on the device (for `wait log` too: a blocking `logcat -T <time>` saw 20/56, 22/24 and 12/12 of the new lines in three emulator sessions and 5/6 on the A04 phone [M]: misses are real but vary from run to run, see `docs/research/wait/emulator-probe.txt`). Nothing is repeated after the request went out: a native timeout or a cut stream is final. In a session: `wait.boot`, `wait.log` (params `regex`, `tag`, `interval_ms`, `timeout_ms`; defaults 180 s / 60 s), always shell-v2; a long wait holds the session because replies are ordered. Listed in `help --json` as `wait`.

## `ready`, `wait gone`, `wait activity`, `wait cool` (read-only waits)

Same frame, flags and envelope head as `wait boot` (global options such as `--timeout` go before the word).
- `adb2 --json -s SERIAL ready [--boot] [--min-free-mb N] [--unlocked]`: booted, package manager answering (`pm path android`; an install fails late without it) and (with the flags) enough free `/data` and an unlocked keyguard. Returns `boot_completed`, `package_manager`, `data_free_mb`, `min_free_mb`, `keyguard_locked` (`null` when unknown). It reports the keyguard and never dismisses it. When the budget ends with free space as the only thing missing (booted, package manager up, unlocked if `--unlocked`) and under `--min-free-mb`, it is status 20 with `reason` `data_free_below_min`; any other blocker is a timeout (30) and `last` shows which. Keeps waiting while the device is absent (right after a reboot), but like `wait boot` it can win on the old boot until adbd drops: wait for the device to go away first. 500 ms interval, 180 s default timeout [E].
- `adb2 --json -s SERIAL wait gone <package[:process]>`: no process named exactly that (`pidof`; a process `com.x:proc` does not count as `com.x`). Not running at the start ends it on the first round (`polls` 1). Returns `pids` (`[]`). 100 ms, 30 s [E].
- `adb2 --json -s SERIAL wait activity <pkg[/Activity]>`: the resumed activity matches; `pkg/.X` and `pkg/pkg.X` are the same, a bare `pkg` matches any of its activities. Returns `activity`, `wanted`. 250 ms, 30 s [E].
- `adb2 --json -s SERIAL wait cool [--max-temp C]`: battery temperature at most C (default 35.0 [E]; a phone idling on USB power can read above it: pass `--max-temp`). Returns `battery_c`, `skin_c`, `thermal_status` (the last two only reported); a timeout (30) has them in `last`. 5 s, 900 s [E].
Plain mode prints `key: value` lines (`ready`), the component (`wait activity`), the temperature (`wait cool`) or nothing (`wait gone`). In a session: `ready {min_free_mb?, unlocked?}`, `wait.gone {package}`, `wait.activity {activity}`, `wait.cool {max_temp?}`, all with `interval_ms?`, `timeout_ms?`. Listed in `help --json` as `wait` and `ready`.

## Recipes: exists today vs planned

The full per-workflow matrix (status, route, ticket, app types) is [../COVERAGE.md](../COVERAGE.md).

| Task | Today | Planned helper |
|---|---|---|
| One property | `adb2 --json shell getprop ro.build.version.sdk`; in a session `agent.getprop` | `adb2 --json info` exists (many facts in one call, see above; `--json` is global, so it goes before the word) |
| Many properties | one `getprop` with `names` in `serve` | same |
| Is a device there | `adb2 --json devices`; in a session `devices`; booted and usable: `adb2 --json --timeout <ms> -s SERIAL ready` | |
| Wait for a device or boot | `adb2 --json wait boot` / `ready` (above); a device to appear: `adb2 --json --timeout <ms> -s SERIAL wait-for-device` (also `wait-for-usb-device`, `wait-for-any-recovery`, ...): status 30 `timeout` when it does not arrive, refused (2) without `--timeout`; in a polling loop prefer one such call over polling `devices` | |
| Wait for a log line | `adb2 --json wait log '<regex>' --tag T` (above) | |
| Run a command and read its exit code | `adb2 --json shell <cmd>`: `exit_code`, `stdout`, `stderr` | |
| Install an APK, start it | `adb2 --json install app.apk`, then `adb2 --json shell am start -n pkg/.Main` (install is a stock passthrough, not time-limited) | `adb2 app run` |
| Screenshot | `adb2 exec-out screencap -p > shot.png` (plain mode) | `adb2 screenshot`, `shot --wait-frame` |
| UI hierarchy | `adb2 exec-out uiautomator dump /dev/tty` (about 2 s on the emulator [M]; served by our resident helper, byte for byte the same, when one is live: 9.5 ms median from a fresh process on the emulator [M] `bench/results/ui-find/20261222-055214-emulator`, 30.2 ms on the A04 over USB, `bench/results/ui-find/20261222-060508-a04`; 18.0 ms inside `serve`, which is the form that meets 20 ms on USB at the median (28 of 100 calls took longer): the device's own dump is 16.7 ms of it, `docs/research/ui-dump-latency.md`) | `adb2 --json ui dump` (XML), `adb2 --json ui find --text T` (matching nodes with tap points; no match is status 20 `ui_no_match`); `ui release` frees the UiAutomation slot for other `uiautomator` users; `ui tap` is [#37](https://github.com/uselflabs/adb2/issues/37). Routes (ADR-0004): `--via auto` (default) uses a live helper, starts one when none is up, and runs the stock recipe `adb shell 'uiautomator dump F; cat F'` when the helper cannot be used; `--via stock` forces the recipe; `--via agent` never falls back. The default route's evidence is `bench/results/ui-find/` (emulator and A04), cited in `help --json` |
| Bounded logcat | `adb2 --json logcat -d -t 200` | `adb2 logcat --pkg X --json` with crash detection |
| Push or pull | `adb2 push` / `adb2 pull` (stock speed, link-bound) | `adb2 sync` (hash-skip) |
| Many devices | loop over `-s <serial>` yourself | `-s all` fan-out |
| Time bound on a command | `adb2 --timeout <ms>`; `timeout_ms` in `serve` | wedged-device latch ([#47](https://github.com/uselflabs/adb2/issues/47)) |
| Benchmark trial (stop, push config, launch, wait for a log marker, temps) | a loop of 15+ adb calls polling `logcat -d` | `adb2 trial` ([#39](https://github.com/uselflabs/adb2/issues/39)); the temperature gate is `wait cool` (above) |
| Look at the screen cheaply | `uiautomator dump` XML (~7k tokens per screen) | `adb2 observe` compact view with ids and diff ([#37](https://github.com/uselflabs/adb2/issues/37)) |
| Know when the app crashes or the screen changes | poll `dumpsys window` / `logcat -d` | `adb2 watch` ([#62](https://github.com/uselflabs/adb2/issues/62)) |
| Put the device back as it was | your own notes | `adb2 prep` / `checkpoint` / `restore` ([#63](https://github.com/uselflabs/adb2/issues/63)) |
| Share a device with other sessions or hosts | a lock script of your own | `adb2 lease` ([#64](https://github.com/uselflabs/adb2/issues/64)) |
| Why is the device offline / unauthorized | read stock's message, guess | `adb2 doctor` ([#65](https://github.com/uselflabs/adb2/issues/65)) |
| Frame timing / jank, CPU, memory for any app type | `dumpsys gfxinfo` (Views/Compose only), `meminfo`, `top` | `adb2 perf` ([#66](https://github.com/uselflabs/adb2/issues/66)) |
| Call adb2 as tools from an agent | `serve --stdio` (JSON-RPC) | `adb2 mcp` ([#61](https://github.com/uselflabs/adb2/issues/61)) |

Anything in the "planned" column does not exist yet. Calling it today is stock's "unknown command" error: it passes through and fails.
