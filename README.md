# adb2

A fast, agent-friendly reimplementation of Android's `adb`, written in Rust.

> **Status: pre-alpha (phase 0).** There is a benchmark harness, a validated baseline, and a plan. The `adb2` binary does nothing useful yet.
> No speedup is claimed until it has been measured. Every number below comes from a saved run in `bench/results/`.

## Why

Stock `adb` spends most of a small command's time on its own client:
- it spawns a process;
- it opens several connections to the adb server;
- the device forks a shell for every command.

| on an Android 17 emulator, Apple M2 Pro | stock adb (median) | measured floor |
|---|---:|---:|
| `adb devices` | 14.9 ms | 0.38 ms (raw server protocol, no process) |
| `adb shell true` | 20.6 ms | 5.4 ms (raw `shell,v2`) |
| `adb shell pm list packages` | 30.1 ms | 3.4 ms (`abb_exec`, byte-identical output) |
| 50× `adb shell getprop` | 1140.7 ms | 120.8 ms in one shell; less with a fork-free device helper (target) |

Source: `bench/results/stock-adb/20261220-170157` (a second run agreed within 11.5% on every median except the bimodal `uiautomator dump`).

What adb2 aims for, in [docs/PLAN.md](docs/PLAN.md):
- **x100 where physics allows it**: batched agent loops, warm caches, and work that can be skipped entirely.
- **Honest ceilings where it doesn't**: bulk transfer is bounded by the link, and a single cold CLI call is bounded by process spawn (2.0 ms).
- **One-call helpers** for multi-step chores: install-and-launch, UI find/tap, logcat with crash detection, wait-for.
- **An interface built for AI agents**: `--json` everywhere, stable exit codes, no prompts, and an MCP/stdio server.
- **Drop-in compatibility**: commands adb2 doesn't implement pass through to stock adb. Google's binary is the behavioural oracle ([ADR-0002](docs/adr/0002-upstream-compatibility.md)).

## Layout

```
crates/adb2-proto   sans-IO wire codecs (smart socket, apacket, sync v1/v2, shell v2)
crates/adb2-core    async client, transports, Op registry
crates/adb2-cli     the `adb2` binary
crates/adb2-agent   device-side helper (Android, runs as shell user)
bench/              verified benchmark harness (run.sh, compare.py, probes/)
tools/              NDK setup, upstream (AOSP) change watch
docs/               plan, ADRs, protocol research
```

## Develop

```sh
cargo build --workspace
cargo nextest run --workspace
tools/setup-ndk.sh                                   # once, for the Android helper
cargo build -p adb2-agent --target aarch64-linux-android
ADB_BENCH_SERIAL=emulator-5580 ADB_BENCH_PORT=5137 bench/run.sh   # never use port 5037
```

The project is developed with AI coding agents. Their working rules are in [CLAUDE.md](CLAUDE.md).

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Not affiliated with Google.
