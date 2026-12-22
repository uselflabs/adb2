# adb2 coverage matrix (living document)

Every common workflow of an Android developer, a test/benchmark loop, or an AI agent, and where adb2 stands on it.
The default target is an ordinary native app (Kotlin/Java, Views or Jetpack Compose); Flutter (LeziBook), React Native
and games on `SurfaceView` are extra cases. Update the row in the same PR that changes a route or status.

**Status:** `done` = adb2 serves it natively today · `passthrough` = works today through stock adb at stock speed
(ADR-0002) · `planned` = ticket open · `research` = needs a research note or probe first · `stock-only` = stock adb is
the answer (no adb2 helper planned, reason given).
**Route** (ADR-0004): `native` (adb2 speaks the protocol), `agent` (resident on-device agent), `helper` (one adb2
call replaces a multi-call recipe), `stock`.
**Gain / tokens:** [M] measured (run cited in the ticket or in `docs/research/`), [E] estimate. Tokens ≈ bytes/4 of
what an agent reads for that step. **Apps:** N = native Views/Compose, F = Flutter, R = React Native, G = games /
`SurfaceView`; "all" = app-agnostic.

Every row whose status is not `done` or `stock-only` has a ticket. Measured references: shell one-shot 19.8 → 7.5 ms
emulator, 55.7 → 38.2 ms USB [M, PLAN §1 / ADR-0004]; passthrough 0.84–0.91× of stock [M, #28]; UI look 7.3k →
0.22k tokens, trial 15 → 1 processes [M, `docs/research/beyond-adb.md`].

## 1. Device setup and connection

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| List devices | `adb devices -l` (1) | native; warm cache in `serve` | — | done | 14.9 → warm 0.005 ms in `serve` [M] | 1 line per device | all |
| Wait for a device / boot | `wait-for-device` + `getprop sys.boot_completed` poll (N) | helper `ready` / `wait boot` (and `--json --timeout wait-for-*`) | #35 | done (default route is the stock poll recipe; native via `--via native`) | no host poll loop with `--via native`; the default route polls from the host [E] | 1 line | all |
| USB device | `adb devices`; unplug/replug folklore | native + `doctor` | #65 | planned | cause in 1 call [E] | ≤ 0.2k | all |
| Wi‑Fi pair / connect | `adb pair host:port code`, `adb connect` (2) | stock | — | stock-only (server-side; nothing to accelerate) | 1.0× | — | all |
| WSL2 ↔ Windows-side server, flaky list | `ADB_SERVER_SOCKET`, restarts, guesswork | native honours all inputs; `doctor` | #65, #54 | planned | [E] | ≤ 0.2k | all |
| Several devices, pick one | `-s SERIAL` on every call | native; status 11 + `next`; `serve` honours `-s/-t/-d/-e` before it (#46) | #33, #46 | done (typed 11); `next` hints planned | — | — | all |
| Same command on all devices | shell loop (N processes) | helper fan-out `-s all` | #42 | planned | wall ≈ slowest device [E, M7] | merged JSON | all |
| Share a device between sessions/hosts | per-project lock script | helper `lease` | #64 | planned | — | 1 line | all |
| Unauthorized / offline diagnosis | read the message, guess | `doctor` + typed status 12/13 | #65 | status done; doctor planned | — | ≤ 0.2k | all |

## 2. Build, install, run

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Install / reinstall / downgrade / grant all (`-r -d -g`) | `adb install …` (1) | helper `install` (abb_exec stream) | #188 | passthrough; planned | link-bound; typed failure [E] | ≤ 0.1k | all |
| Split APKs | `install-multiple` (1) | helper `install` | #188 | passthrough; planned | [E] | ≤ 0.1k | all |
| AAB | `bundletool build-apks` + `install-apks` (2+) | helper `install app.aab` | #188 | planned | 1 call [E] | ≤ 0.1k | all |
| Uninstall / keep data | `adb uninstall [-k]`, `pm uninstall -k` (1) | passthrough; `app reset` | #38 | passthrough | 1.0× | — | all |
| Launch activity / intent extras | `am start -W -n pkg/.Act --es k v` (1) | native shell; helper `app run --wait-launch` | #38 | done (shell); helper planned | ≈12 ms client overhead saved per call [M, measured on `shell true`; no ratio for `am start` itself] | ≤ 0.1k | all |
| Deep link | `am start -a VIEW -d URI` (1) | helper `deeplink` | #42 | planned | — | ≤ 0.1k | all |
| Force-stop / clear | `am force-stop`, `pm clear` (1 each) | native shell; abb_exec in helpers | #38, #57 | done (shell) | `pm` via abb 4.65× per request [M, call-latency] | — | all |
| Grant / revoke, keep granted after reinstall | `pm grant` per permission; polling every 2 s in some suites | helper `app grant --keep` | #38 | planned | 300–2,500 processes per suite → 1 [C, PLAN §5 #22] | — | all |
| App info / version / paths / pid | `dumpsys package` (244 KB ≈ 61k tokens [M]) + grep | helper `app info` | #38 | planned | — | ≤ 0.2k vs 61k [M bytes / E] | all |
| Fresh install timing (to first frame / marker) | 5 manual steps | helper `fresh-start` | #39 | planned | — | 1 JSON | all |

## 3. Debug

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Logcat by tag/pkg/level, bounded | `logcat -d -s TAG`, `--pid $(pidof)` (2) | native/helper `logcat --pkg --until` | #40, #48 | passthrough; planned | — | summary 1.6 KB vs 1.35 MB [M] | all |
| Wait for a log line | `logcat -d` every 1 s | helper `wait log` (blocking `logcat -e -m 1`) | #35 | planned | lag 0–1 s → ≈0.1 s [M stand-in] | 1 line | all |
| Crash (Java/Kotlin, native), ANR, tombstone | `logcat -b crash`, `dumpsys dropbox`, `/data/anr` (several) | helper `crash` bundle | #40 | planned | — | ≈0.4k [E] | N, F (Dart errors in `flutter` log), R (`ReactNativeJS`), G (native) |
| Live event stream (activity, crash, process) | poll `dumpsys window` (52 KB/poll [M]) | `watch` | #62 | planned | push vs poll | ~100 B/event [E] | all |
| Java debugger attach (JDWP) | `adb jdwp`, `adb forward tcp:N jdwp:PID` (2) | helper `jdwp` (managed forward) | #70 | planned | — | 1 line | N (debuggable) |
| Dart VM service (Flutter DevTools) | find URI in log + `adb forward` (2+) | helper `vmservice` | #70 | planned | — | 1 line | F |
| Heap dump | `am dumpheap PID file` + `pull` + a tool | helper `heap` (host summary) | #70 | planned | — | ≤ 0.5k summary [E] | N (Java heap), all (native `-n`) |
| Method profile | `am profile start/stop` + pull | helper `profile`, Perfetto | #70, #66 | planned | — | ≤ 0.5k | N; F via VM service |
| Bugreport | `adb bugreport f.zip` | passthrough (+ global `--timeout`) | #31 | passthrough | 1.0× | — | all |
| dumpsys sections | `dumpsys X` (1) | native shell; abb_exec in helpers | #57 | done (shell) | ≈12 ms client overhead saved per call [M, `shell true`] | — | all |
| StrictMode / debug flags | `setprop`, developer settings | stock | — | stock-only (rare, one call) | — | — | N |

## 4. Test

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Instrumentation (Espresso, Compose UI tests) | `am instrument -w -r …` + parse status lines | helper `test` | #68 | planned | — | 1 line per failure [E] | N |
| Flutter `integration_test` | `flutter test` spawns adb many times | adb2 as `adb` under Flutter (PLAN §5 #18); `test` | #68 | research (call trace first) | [E] | — | F |
| Screenshot tests (golden images) | `screencap -p` (595 ms emulator, 1,652 ms USB [M]) | helper `shot --wait-frame` | #36 | planned | ~4–6× single [E, PLAN §2] | path + flags | all |
| Macrobenchmark / Baseline Profiles | Gradle task, `am instrument` + pull JSON | helper `test` (pull + summary) | #68 | planned | — | summary | N |
| Monkey | `monkey -p pkg N` (1) | stock + `crash` afterwards | #40 | stock-only (one call) | — | — | all |
| Benchmark trial loop (LeziBook) | 15–150+ calls per trial | helper `trial` | #39 | planned | processes 15 → 1 [M stand-in], ≈153 → 1 [C-derived] | 1 JSON | all |
| Leave the device clean after tests | ad-hoc | `prep` / `checkpoint` / `restore` | #63 | planned | — | `changes[]` | all |

## 5. Performance

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Startup time | `am start -W` (TotalTime) | helper `app run --wait-launch`, `fresh-start` | #38, #39 | planned | — | 1 line | all |
| Frame timing / jank | `dumpsys gfxinfo pkg framestats` (HWUI only) | helper `perf` (Perfetto/SurfaceFlinger; gfxinfo fast path) | #66 | planned | — | ≤ 1k | N (gfxinfo), all (Perfetto) [E]; F add-on via VM service |
| Perfetto / systrace | `perfetto -c cfg -o f` + pull + UI | helper `perf --trace` (host `trace_processor` summary) | #66 | planned | — | ≤ 1k summary | all |
| CPU / memory | `top -n 1`, `dumpsys meminfo pkg` per sample | `perf`; agent samples `/proc` | #66 | planned | no process per sample [E] | ≤ 0.2k | all |
| Thermal / battery, wait until cool | `dumpsys battery` every 20 s (673 B) | helper `wait cool` (`cmd battery get temp`, 4 B [M]) | #35 | planned | correctness, not speed | 1 line | all |
| Network usage | `dumpsys netstats` | stock | — | stock-only for now (no consumer ask) | — | — | all |

## 6. UI automation

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| UI tree | `uiautomator dump` + `cat` (2; 2.1–2.7 s [M]) | helper `observe` (compact, ids, diff) | #37 | planned | 7.3k → 0.22k tokens [M bytes] | ≈0.2k | N (Compose `testTag` needs `testTagsAsResourceId`), F (semantics), R, WebView partial; G ✗ |
| Tap / type / swipe / keyevent | `input tap X Y` + coordinate math (1–3) | helper `tap #id`, `type`, stale check | #37, #42 | planned | 9 → 3 calls in the agent loop [E] | ≤ 0.1k | as above; G by coordinates |
| Unicode text input | `input text` escaping (breaks on non-ASCII) | helper `input text` | #42 | planned | correctness | — | all |
| Wait for UI text / stable | dump + grep every N s | `wait ui --stable` | #35, #37 | planned | — | 1 line | as UI tree |
| System dialogs (permission, ANR) | `dumpsys window` + hard-coded taps | helper `dialog dismiss` | #42 | planned | — | 1 line | all |
| Screenshot | `exec-out screencap -p` (595 ms / 1,652 ms [M]) | `shot` (fast path, black/stale detection) | #36 | passthrough; planned | ~4–6× [E] | path only | all |
| Screen record | `screenrecord` + Ctrl‑C + `pull` (3) | helper `shot --record` | #36 | planned | — | path only | all |
| Rotation, dark mode, locale, font scale, density, size | `settings put …`, `cmd uimode night yes`, `wm density/size` (1 each, rarely restored) | `prep --rotation/--night/--font-scale/--density` with restore | #63 | planned | restore verified | `changes[]` | all |

## 7. Files and app data

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Push / pull | `adb push/pull` (1; link-bound) | passthrough; batch + sync v2 | #41 | passthrough | 1.0× (bulk is link-bound [M]) | — | all |
| Re-sync an unchanged tree | push everything (`--sync` = timestamps) | `sync` hash-skip | #41 | planned | work avoided [E] | counts | all |
| Many small files | one push (pipelined, 128 deferred acks [C]) | `sync` tar stream — probe first | #41 | research | unproven [E] | — | all |
| App sandbox seed (run-as) | N pushes + `run-as cp` + poll | `seed` | #41 | planned | — | — | N, F, R (debuggable) |
| Databases / SharedPreferences / DataStore | `run-as pkg cat …` + host tools | helper `data` snapshot; live via the agent in run-as mode (`runas_app.te` allows exec from the app home [C]) | #70 | planned | — | ≤ 0.5k | N, F plugins, R (debuggable) |
| Backup / restore | `adb backup` (deprecated), `bmgr` | stock | — | stock-only (deprecated path) | — | — | all |

## 8. System state

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Device facts (model, sdk, abi, screen, battery, focus) | 8–20 calls + parsing | helper `info` | #34 | planned | [E] | ≤ 0.2k | all |
| Props | `getprop X` (1) | native shell; agent in `serve` | #56, #59, #60 | done (`serve`: 1000 getprops 3.4 ms emu [M]) | — | — | all |
| Settings get/put, save/restore | `settings get/put` (1 each) | helper batch + checkpoint | #34, #63 | planned | — | — | all |
| Animations off, stay-awake, demo mode | 3–6 calls, rarely restored | `prep` | #63 | planned | — | `changes[]` | all |
| Time / timezone | `settings put global auto_time`, `setprop persist.sys.timezone` (root for clock) | `prep --timezone`; clock = emulator/root only | #63 | planned | — | — | all |
| Airplane / Wi‑Fi / data | `cmd connectivity airplane-mode`, `svc wifi/data` | `prep` with restore | #63 | planned | — | — | all |
| Mock location | emulator `geo fix`; phones need a mock-location app | `emu geo` (emulator) | #71 | planned (emulator) | — | — | all |
| Notifications (read / post) | `dumpsys notification`, `cmd notification post` | `watch --kinds notification` | #62 | planned | — | ~100 B/event | all |

## 9. Network

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| forward / reverse | `adb forward/reverse` + port bookkeeping | managed ports, cleanup on exit | #42 | passthrough; planned | — | — | all |
| HTTP proxy | `settings put global http_proxy` (+ undo) | `prep --proxy` with restore | #63 | planned | — | — | all |
| Network shaping | emulator console `network speed/delay` | `emu network` (emulator only) | #71 | planned | — | — | all |
| Reverse tethering | VPN app (gnirehtet) | — | — | stock-only / rejected (needs an installed VPN app, beyond-adb.md §3c) | — | — | all |

## 10. Emulator control

| Workflow | Stock today (calls) | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Snapshots save/load | `adb emu avd snapshot …` + console token | `emu snapshot` (also #63 backend) | #71 | planned | — | — | all |
| geo / sms / battery / rotate | `adb emu geo fix …` etc. | `emu …`; battery also `cmd battery set` (works on the emulator [M]) | #71 | planned | — | — | all |
| Kill an emulator (only your own) | `adb emu kill` | `emu kill` | #71 | planned | — | — | all |
| Windows-side emulators from WSL2 | token file on the other OS, console on Windows loopback | `emu` WSL2 route | #71 | planned | — | — | all |

## 11. Agent integration

| Workflow | Stock today | adb2 route | Ticket | Status | Gain | Tokens/step | Apps |
|---|---|---|---|---|---|---|---|
| Typed results and exit codes | parse text | `--json` envelope (ADR-0003) | — | done | — | envelope | all |
| Warm session, many calls | a process per call | `serve --stdio` | — | done | 1000 getprops 3.4 ms emu / 7 ms USB [M] | — | all |
| Self-description | read docs | `help --json`, `rpc.discover` | #33 | done | — | — | all |
| MCP tools | none | `adb2 mcp` | #61 | planned | 0 spawns per step [E] | `tools/list` ≤ 2k | all |
| Fast one-shot calls | stock client ~15 ms overhead | resident agent, `adb2d` | #56, #59, #60 | planned | 3.8 ms vs 19 ms stock getprop [M, stand-in] | — | all |
| Global timeout, wedged device | home-made `timeout` wrappers | `--timeout`, latch | #31, #47 | planned | — | — | all |
