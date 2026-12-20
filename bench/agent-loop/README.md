# agent-loop: a realistic agent flow, stock adb vs adb2, same session

Issue #14 (Phase 1.5 / B). Two flows an AI agent or a benchmark harness really runs, each executed by
four variants on one device and one private adb server, interleaved round by round (the variant order
rotates every round), every step verified.

| variant | what it is |
|---|---|
| `stock` | stock adb CLI, one process per call, as an agent does today |
| `cli` | `adb2` as a drop-in: the same commands with the adb2 binary (native `devices`/`shell`/`exec-out`, passthrough to stock for the rest; the route of every call comes from `ADB2_VIA_LOG`) |
| `serve` | ONE `adb2 serve --stdio` session for the whole flow. Cold: the process spawn, device-list cache fill and agent open are inside the timed region (the agent file is already deployed, as after first use). Uses `devices` from the cache, `getprop` names through the agent, `agent.exec`, `agent.read_file`, `shell` (shell v2), and pipelines independent requests (the 10 info reads) in one write |
| `warm` | the same, but the session was opened before timing and is reused across runs: what a resident consumer sees. Never mixed with `serve` |

## Flows

- `settings`: devices; device info as a stock-adb agent reads it (10 reads: 5 props, `wm size`, `wm density`, `dumpsys battery`, foreground window, default IME); launch Settings and wait for focus; screenshot; `uiautomator dump` + read the file + host-side bounds parse; `input tap` on "Network & internet"; poll until the focus moves to another Settings screen; screenshot; HOME and poll until the launcher has focus.
  Verified after each run: PNG signature and IHDR size equal to `wm size` for both shots, the shots differ and are not tiny, the UI node was found, focus moved (`Settings` -> `SubSettings`), the launcher has focus at the end, and the info values equal stock's.
- `trial`: a benchmark trial as the real consumer runs it (PLAN section 5 #15): devices; battery + thermalservice before; push a 2 KB config to /data/local/tmp; `am force-stop`; `logcat -c`; `am start`; `input keyevent`; poll `logcat -d -s TAG` for a marker; `logcat -d -s TAG`; write a result file on the device (a stand-in for the app); pull it; battery + thermalservice after. The app is the system Settings (no install, so no `install -r`), the marker is `ActivityTaskManager: Displayed com.android.settings/.Settings`.
  Verified: pushed file hash equals the local one on the device, the marker is in the collected logcat and in the pulled file, battery and thermal dumps are non-empty.
  Adb overhead = total minus the app-bound window (`input keyevent`, which blocks while the app launches, plus the marker wait).

A run whose verification fails is recorded `ok: false` and excluded (the tables print the count). Host-side polling sleeps 200 ms in every variant.

## Run

```
# once: release build and the agent for the device ABI
cargo build --release -p adb2-cli --bins
cargo build --release -p adb2-agent --target aarch64-linux-android
mkdir -p $SCRATCH/agentdir && cp target/aarch64-linux-android/release/adb2-agent $SCRATCH/agentdir/adb2-agent-aarch64-linux-android
# your own emulator and server: see .claude/skills/device-lab/SKILL.md (private port 5130-5199, console 5560-5584)
ADB_BENCH_SERIAL=emulator-5576 ADB_BENCH_PORT=5145 ADB2_AGENT_DIR=$SCRATCH/agentdir \
  SETTINGS_REPEATS=12 TRIAL_REPEATS=8 ADB_BENCH_SESSION=<id> bench/agent-loop/run.sh
```

`run.sh` refuses port 5037, verifies each flow for every variant before any timing (`BENCH_VERIFY_ONLY=1` stops there), waits until `pgrep -x rustc` is empty and host load1 < 4 before every run (load recorded per run), and writes `bench/results/agent-loop/<ts>/` with `env.txt` (session, device boot_id, binary sha256, git HEAD, loadavg), `runs-<flow>.jsonl` (per-run, per-step ns, processes, routes) and `tables.md` (from `summarize.py`).

## What it does not claim

- Emulator numbers are not USB numbers. The phone run is a separate, later step.
- `adb2 serve` has no sync/install yet: `serve` pushes the config through shell v2 (`echo <base64> | base64 -d`, labelled `shell-v2(b64 push emulation)`) and pulls with `agent.read_file` (files up to 1 MiB). Those two steps are not a measurement of a native `push`.
- Several steps are device-bound (`uiautomator dump` about 2.3 s, app launch, `input` while an app starts), identical for every variant. The per-step table shows where adb overhead is and is not the cost.
