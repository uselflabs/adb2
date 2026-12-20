# Beyond adb: what adb2 can do that stock adb does not (researched 2026-12-21)

Question: which capabilities that stock `adb` does **not** offer can adb2 do very well, for AI agents and for
automated test/benchmark loops? The answer must hold up for adb2's main real consumer, LeziBook (a Flutter app; adb
inside WSL2 talking to Windows-side emulators and a USB phone; a benchmark trial loop run 8–16× an hour; a device-lock
script shared by parallel agent sessions), and it must make agents the primary user (coordinator note, 2026-12-21).

**Scope: every Android app, not one consumer.** LeziBook (Flutter) is one consumer and supplied the trial loop, but
the default target is an ordinary native app (Kotlin/Java, Views or Jetpack Compose); Flutter, React Native, WebView
and games on a `SurfaceView` are additional cases. Every probe here ran against a native app (AOSP Settings, Views +
Preference screens) and §3/§5 carry an "app types" note per capability (user correction, 2026-12-21).

Labels: [M] measured here (run dir cited), [C] cited (file or URL given), [E] estimate. Everything adb2-side that does
not exist yet is [E] unless a stand-in was measured; a stand-in is named as such.

Run dir for every [M] below: `bench/results/beyond-adb/20261221-014005/` (emulator Pixel_10_b, Android 17, stock adb
1.0.41 / 37.0.0, private server; host load1 5.0–5.4 during the timed parts, so wall times are indicative; process
counts and bytes do not depend on load; see `NOTES.md`, `env.txt`). The emulator ran only for the probes and was
stopped before the doc was written.

## TL;DR

| Rank | Capability | Ticket | Wow metric for the site |
|---|---|---|---|
| 1 | `trial` + `wait` (log, gone, cool, ui) in **one device-side stream** | #39, #35 | **15 adb processes → 1** per stand-in trial [M]; a real 2-min trial after 8 min of cooling: **≈153 → 1** [C-derived]; marker seen ≈0.1 s after it is logged instead of 0–1 s (polling) [M/E] |
| 2 | `observe`: compact UI view with stable ids, screen diff, element-addressed `tap #3` | #37 | **one screen look: 7.3k → 0.22k tokens (32×)** [M bytes]; agent loop 14.4k (stock, grepped) → ≈0.4k tokens [M stock / M-bytes + E adb2] |
| 3 | `adb2 mcp` + `help --json` + `next` hints in every error | #33, new #61 | an agent learns and drives a device with **0 docs read, 0 process spawns per step** [E] |
| 4 | crash triage bundle (`crash` / part of `logcat --pkg`) | #40 | "anything wrong?" in **≈0.4k tokens**, vs a whole-buffer read of 336k (worst case) or ≈28k for `*:E` [M bytes / E] |
| 5 | `watch`: one NDJSON stream of device events (activity, process death, crash, ANR, notification, battery, log match) | new #62 | **polling `dumpsys window` (52 KB/poll) → ~100 B per event, pushed** [M bytes / E] |
| 6 | `checkpoint` / `restore` / `prep` (settings, permissions, app-ops, animations, stay-awake, demo mode) | new #63, #34 | **"left the device as found": N items restored and verified** [E] |
| 7 | `perf`: one Perfetto-backed summary of frames (all app types), CPU and memory per trial | new #66 | **jank % and CPU per trial in one JSON**, no `dumpsys` polling [E] |
| 8 | `lease`: device lock across processes, sessions and hosts (WSL2 + Windows) | new #64 | **"device busy → held by X until T"** in one call, released when the holder dies [E] |
| 9 | `doctor`: explains and fixes offline / unauthorized / two servers / WSL2 device-list flakiness | new #65 | **"why is my device offline?" → 1 call with the cause and the next command** [E] |

```mermaid
xychart-beta
    title "Tokens an agent reads for one screen look (bytes/4, emulator)"
    x-axis ["stock: Settings", "adb2: Settings", "stock: next screen", "adb2: next screen"]
    y-axis "tokens" 0 --> 8000
    bar [7332, 224, 6938, 177]
```
Stock = `uiautomator dump` XML; adb2 = the compact form made by `bench/probes/beyond-adb/compact_ui.py` from the same
dump (bytes in `tokens.tsv`). Other questions, same method: battery temperature 169 tokens (`dumpsys battery`) vs 1
(`cmd battery get temp`); the 4-step agent loop of §4 14.4k (stock, with `dumpsys window` grepped; 27.3k unfiltered)
vs ≈0.4k.

```mermaid
xychart-beta
    title "adb processes per benchmark trial (LeziBook recipe shape)"
    x-axis ["stock 5s stand-in", "adb2 5s stand-in", "stock real trial", "adb2 real trial"]
    y-axis "processes" 0 --> 160
    bar [15, 1, 153, 1]
```
Stand-in values [M]; real trial = 2-min run after 8 min of cooling [C-derived from the consumer's script].

## 1. The agent-first rules (apply to every finalist)

The user's addition: optimise for AI agents as the primary user. These rules become acceptance items on every ticket
below, next to ADR-0004's.

1. **Token budget.** The default output answers the question and nothing else.
   - UI: short indexed lines (`#3 LinearLayout "Network & internet · Mobile, Wi‑Fi, hotspot" @540,719 [tap]`), not XML.
     Measured on two Settings screens: 29,326 → 896 bytes and 27,750 → 707 bytes [M, `raw/ui_*.compact`].
   - A second look is a **diff** ("+ #5 … / − …"), or the whole compact view when most of it changed. The probe only
     exercised the second case (a new screen: `screen changed` header + the 707-byte view); the size of an
     incremental diff on a small change is not measured yet [E].
   - Logs: counts per level, top tags, deduplicated E/F lines with counts (whole buffer 1,346,718 → 1,622 bytes [M];
     whole-buffer reading is the worst case, a careful agent reads `-b crash` or `*:E`, ≈28k tokens here [E: 757 E
     lines × ~150 B]).
   - Health facts: `cmd battery get temp` prints 4 bytes where `dumpsys battery` prints 673 and `dumpsys
     thermalservice` 1,004 [M].
   - Every command takes `--fields a,b` and `--max-bytes N`; anything cut says `truncated: true` and how to get the rest.
   - The site shows **tokens per step** (bytes/4 [E-method], bytes [M]) next to wall time.
2. **Stable ids.** Every observation has an `epoch`; elements are `#<n>` within it. `tap #3` checks the element is
   still there (same label at the same bounds, two samples `--stable` ms apart) and fails with `kind: stale` plus
   `next: "observe again"` instead of tapping whatever moved under those coordinates. Events in `watch` carry a
   monotonic `seq` so a follow-up call can say `since: 41`.
3. **One call answers the whole question**: state plus evidence. `trial` returns the marker line, the tagged log, the
   temperatures before/after and what it restored; `observe` returns focus + compact tree + any new crash.
   Sessions (`serve --stdio`, `adb2 mcp`) for multi-step work; batching where one round trip can do it.
4. **Safe to retry.** Read-only and state-setting commands are idempotent (`prep`, `restore`, `lease take` by the same
   holder). Actions that are not (`tap`, `am start`) never run twice inside adb2 (PR #22 rule) and report
   `may_have_run: true` on an ambiguous failure, so the agent decides.
5. **Every wait is bounded** (`--timeout`, #31), and a timeout returns what was seen so far (last log lines, last
   frame/tree), not just "timeout".
6. **Discoverable.** `adb2 help --json` and MCP `tools/list` give each tool's schema, one example call, the route
   (`native|agent|stock`), and whether it changes the device. Every error carries `kind`, a human `message` and a
   machine `next` (examples: `unauthorized → "ask the user to accept the RSA prompt on the device"`,
   `busy → "held by <session> until 14:20; retry after or pick another serial"`,
   `server_version → "another adb (Windows side?) owns port 5037; run adb2 doctor"`).
7. **Safe for autonomous use.** `--dry-run` lists what a command would change (`changes: [{kind:"setting",
   key:"global/window_animation_scale", from:"1", to:"0"}]`); `trial` and `prep` restore what they changed; destructive
   ops (`uninstall`, `pm clear`, `wipe`, `reboot`) are marked `destructive` in `help --json` and in the MCP tool
   `annotations` [C: MCP spec 2025-06-18, server/tools: "`annotations`: optional properties describing tool
   behavior", which clients must treat as untrusted; the hint names are in the spec's schema], and need an explicit
   `confirm: true` in MCP mode.

## 2. Candidates (17, by angle)

| # | Candidate | Angle | Stock today | Verdict |
|---|---|---|---|---|
| 1 | `trial` runner (one JSON per trial) | device process model | 15–150+ adb processes per trial | **finalist (1)** |
| 2 | `wait` for anything: log line, pid gone, activity, UI text/stable, idle, **cool temp** | device process model | sleep + poll loops | **finalist (1)**, with trial |
| 3 | compact UI view + element ids + stability check | token cost / Android framework | uiautomator XML + host regex | **finalist (2)** |
| 4 | screen diff "what changed since my last look" | caching / avoiding work | full re-dump every look | **finalist (2)**, part of observe |
| 5 | MCP server over `serve` | host process model / agent integration | none | **finalist (3)** |
| 6 | self-description (`help --json`), `next` hints | agent integration | read docs, parse prose errors | **finalist (3)**, #33 |
| 7 | unified NDJSON device event stream (`watch`) | Android framework (event log) | poll `dumpsys window`, `logcat -d` | **finalist (5)** |
| 8 | checkpoint/restore + `prep` | Android framework (settings, pm, appops) | ad-hoc script, often never restored | **finalist (6)** |
| 9 | crash/ANR/tombstone triage bundle | avoiding work (summarise on device) | grep a 1.3 MB logcat | **finalist (4)**, #40 |
| 10 | device lease across processes and hosts | host/device coordination | a consumer's lock script (host dir, mkdir) | **finalist (8)** |
| 11 | `doctor` for offline/unauthorized/WSL2 | host environment | folklore | **finalist (9)** |
| 12 | multi-device fan-out `-s all` | host process model | shell for-loops | already #42 (M7); not re-ranked |
| 13 | perf sampling (CPU/mem/frame timing) for every app type | Android framework (Perfetto, SurfaceFlinger) / device process model | `dumpsys meminfo/gfxinfo` per sample; gfxinfo is HWUI-only | **finalist (#66, rank 7)**, see §3b |
| 14 | record/replay of an agent session | caching / reproducibility | none | later (M8); needs `watch` + `observe` first |
| 15 | content-addressed sync/seed | avoiding work | push everything | already #41 / M6 |
| 16 | network shaping / managed ports | transport | `adb forward` bookkeeping, emulator console | ports in #42; shaping is emulator-only (`emu network`), low demand: dropped |
| 17 | `emu` snapshot as whole-device checkpoint | OS / emulator | `adb emu avd snapshot …` + console auth | inside #63 as the emulator backend |

Why these nine: they are the ones where stock adb has **no** single-call answer at all (1–11), they hit LeziBook's
measured pain (trial loop, cooling, lock script, flaky device list, ~25 screenshots and UI polls per QA run, #17), and
each one is cheap to verify against a stock recipe (ADR-0004 §5).

## 3. Finalists

### 1. `trial` + `wait` (incl. `wait cool`) in one device-side stream — #39, #35

**Problem.** LeziBook's benchmark trial script [C: its benchmark-matrix script, read 2026-12-21] runs per variant: force-stop, write
`env.json`, screen off, then `dumpsys battery` every **20 s** until cool (5–12 min), wake, read temp, `logcat -c`,
launch, then `logcat -d -s flutter | grep` **every second** until the done marker (up to 600 s), read temp, dump the
log again. Per trial that is 9 fixed calls + 1 per second of run + 1 per 20 s of cooling: a 2-minute run after 8
minutes of cooling is **≈153 adb processes** [C-derived from the script], 8–16× an hour (PLAN §5 #15). Each poll
re-reads the whole `flutter` buffer, and the marker is seen up to 1 s late. (The "20–40 calls" figure in PLAN §5
undercounts the polls.)

**Measured stand-in [M, `trial.ndjson`].** Same steps on the emulator with a stand-in app that logs the marker 5 s
after it is started, 4 interleaved rounds each:

| Recipe | adb processes | wall, median (min–max) | marker → host knows |
|---|---:|---:|---:|
| stock loop (script shape: 9 setup calls, 1 s polls, final temp + dump) | **15** | 6,091 ms (6,054–6,282) | 235 ms median (phase-locked in this probe; 0–1,000 ms in real use) |
| one device script (`trial_device.sh`) in **one** `adb shell` | **1** | 5,103 ms (5,075–5,109) | ≈100 ms (includes the final temp read, log dump and adb teardown) |

The two wall times are **not** comparable as a ratio: in the one-call run the stand-in's 5 s started before the device
script's setup (so setup is hidden inside the 5 s), and `trial_device.sh` skipped three of the stock steps (`env.json`
write, SLEEP/WAKEUP keyevents). What the run supports: 15 → 1 processes, and ≈0.1 s from marker to answer without
polling. The stock setup (9 calls incl. two `input keyevent` JVM starts) took ≈0.8 s [M, wall − 5 s − lag − tail];
most of that is device work that adb2 also pays, so the time win per trial is the polling lag (≈0.5 s on average
[E]) plus ~15 ms of client overhead per avoided process [M, PLAN §1] — modest. The real wins are the process count,
the host load (≈150 processes per trial, 1.2k–2.4k an hour), a reliable marker, and one JSON result. A like-for-like
timing (stand-in started after `monkey` inside the script, all steps present) is the first item of #39's benchmark.

**Mechanism.** `adb2 trial <pkg[/act]> --env-file F:dst --until-log RE [--tag T] --cool-below 33.5 --cool-timeout 20m
--timeout 10m --json` runs one device-side program (the resident agent's op, or a stock `sh` script as the fallback
route) that: force-stops, places files, waits cool, launches, **blocks** on `logcat -s T -e RE -m 1` (no polling;
`logcat --help` lists `-e/--regex` and `-m/--max-count` on Android 17 [M]), samples temperature before/after, returns the tagged lines since launch and the
`restored[]` list. `wait cool` reads `cmd battery get temp` (4 bytes, 22.6 ms per stock call vs 25.7 ms for `dumpsys
battery` [M, `temp_read.json`]); inside the agent or `abb_exec` it costs no fork. Sysfs is not an option for the shell
uid: `/sys/class/power_supply/battery/temp` and `thermal_zone*/temp` are `Permission denied` on the emulator [M].
Thermal status (not just battery temp) comes from `dumpsys thermalservice` "Current temperatures from HAL" [M].

**Correct (ADR-0004).** Stock recipe = the loop above, runnable with `--via stock`; verification = same marker line,
same tagged lines (compare as sets: the stock loop's last dump may include lines after the marker), temperatures within
one sample. Bounded: `--cool-timeout` and `--timeout` are required. `wait cool` is **correctness, not speed**: cooling
is physics; the win is no host polling, a reliable reading, and the cooling time reported.

**Testable on the emulator.** `cmd battery set temp 412` makes the emulator report 41.2 °C and `cmd battery reset`
undoes it [M] — so the `wait cool` kill test runs without heating a phone. (`cmd thermalservice inject-temperature`
rejected type `2` on Android 17 [M]; it wants the type name.)

**Risks.** Leaving the screen off or the app stopped if the host dies → the device-side program restores on its own
deadline. `logcat -c` clears other sessions' logs → use `-T <launch time>` instead (no clear). Battery temp ≠ SoC temp
on phones → report both sources. **Cost:** M (stock-route script first, agent op second).

**Wow:** "trial: 15 → 1 adb processes [M, stand-in]; real trial ≈153 → 1 [C-derived]; marker seen in ≈0.1 s, not
0–1 s".
**Kill test:** on the USB phone, a 60 s stand-in trial with identical steps on both sides: adb2 wall ≤ stock wall
− 0.3 s, one process, identical marker and tagged lines (set-equal) in 10/10 runs.

### 2. `observe`: compact UI + stable ids + diff, element-addressed actions — #37 (+ M3/M4)

**Problem.** An agent "looks" with `uiautomator dump` + `cat` (LeziBook's QA script, functions `ui_tree`/`tap_text`
[C]): 2 processes, ~2 s on the device (PLAN §1 [M]), and ~7k tokens of XML per look. Flutter semantics show up as
`content-desc` in that dump [C: that script's comment and its `tap_text` regex], so the same view works for LeziBook.

**Measured [M].** The stock agent loop (`agent_loop_stock.py`: open Settings → tap "Network & internet" → verify
"Airplane mode" is off → check focus and crash buffer): **9 adb processes, 5.8–6.4 s, 109 KB read ≈ 27.3k tokens** (3
rounds), of which 51.8 KB is an unfiltered `dumpsys window`; an agent that greps it reads ≈57 KB ≈ **14.4k tokens**.
The same answers in compact form, made from the same dumps: Settings view 896 B, next screen 707 B, focus 89 B, crash
buffer 0 B → **1,692 B ≈ 423 tokens (≈34× fewer than the grepped stock loop)**. A switch row keeps its state
(`#5 LinearLayout "Airplane mode" @540,777 [tap] [check] [unchecked]`).

**Mechanism.** `adb2 observe [--diff] [--max-bytes N]` → `{epoch, focus, view, crashes_since}`; `adb2 tap '#3'|--text T
[--stable 300ms]`, `type '#7' "text"`. Backends by route: (a) stock dump + host compaction (same speed as stock, already
≈34× fewer tokens), (b) warm UiAutomation in the dex helper (M4) when measured faster. Compaction rules: actionable nodes
absorb their labels; checkable children bubble state; ids are document order within an epoch.

**Correct.** Stock recipe = dump + cat + parse (same compaction run on its XML → identical view; test with recorded
XML fixtures). Taps check the element first (stale → error with `next`). **Risks:** UiAutomation is one-at-a-time per
device; a warm helper may collide with `uiautomator dump` or an instrumentation run (`flutter test integration_test`)
— unverified, probe before M4 ships; fall back to backend (a). Compaction loses info → `--view full` returns XML.
**Cost:** S for (a), L for (b).

**Wow:** "one look: 7.3k → 0.22k tokens (32×); agent loop 14.4k → 0.4k tokens and 9 → 3 calls (0 spawns in a session)".
Time stays ~stock with backend (a) [E]; the time win needs M4.
**Kill test:** on 20 recorded screens (Settings + LeziBook QA flows), compact view ≤ 10% of the XML bytes and an
agent-replay of 3 flows succeeds with ids only (no coordinates) 3/3.

### 3. `adb2 mcp`, `help --json`, `next` hints — #33 + new #61

**Problem.** Agents learn adb from prose and parse text; each step is a new process.
**Mechanism.** `adb2 mcp` = the `serve --stdio` dispatcher plus MCP's `initialize` / `tools/list` / `tools/call`.
stdio transport: newline-delimited JSON-RPC, nothing but MCP messages on stdout, logs on stderr [C: MCP spec 2025-06-18,
basic/transports] — `serve` already obeys exactly this framing (docs/agent-protocol.md). A small tool set keeps
`tools/list` cheap: `devices`, `observe`, `act` (tap/type/key/swipe by id/text), `wait`, `app` (start/stop/reset/
install), `logs` (summary/query/crash), `trial`, `checkpoint`, `lease`, `shell` (marked not read-only). Each with
`inputSchema`, `outputSchema` + `structuredContent` (the spec's typed result, so the compact text and the JSON travel
together) [C: spec 2025-06-18, server/tools], behaviour annotations, and one example. Target: `tools/list` ≤ 2k tokens
[E]; measure it in CI and fail when it grows past budget.
**Correct.** Same ops, same routes, same `via` as the CLI; MCP is a framing, not a new backend. **Risks:** spec churn
(pin a version, negotiate in `initialize`); MCP clients that spawn one server per chat → cold start, solved by #59/#60.
**Cost:** S–M. **Wow:** "zero docs read: the agent's first call lists every tool with an example; 0 spawns per step".
**Kill test:** a fresh agent session with only `adb2 mcp` attached completes the agent-loop task without reading any
file; `tools/list` ≤ 2k tokens.

### 4. Crash triage bundle — #40

**Problem.** "Did anything go wrong, and why?" means reading logcat (whole buffer 1.35 MB ≈ 336k tokens [M], the
worst case; `*:E` ≈ 28k [E]) or knowing about `-b crash`, dropbox, tombstones and ANR traces.
**Mechanism.** `adb2 crash [--pkg P] [--since launch|T]` → `{crashes:[{pkg,pid,signal|exception,top_frames,first_seen}],
anrs:[…], tombstones:[names], log_summary}`; the summary form measured 1,622 B for the whole buffer [M,
`log_summary.py`]. On device: `logcat -b crash -d`, `dumpsys dropbox --print` for `data_app_crash`/`data_app_anr`
entries, tombstone names via `ls /data/tombstones` when readable (often not for shell [E]); a screenshot path optional.
**Correct.** Stock recipe = those commands; verification: an injected crash (`am crash PKG`) appears with the same
exception text. **Cost:** S. **Wow:** "anything wrong? → a 0.4k-token answer with the exception and top frames"; tokens vs the
`*:E` recipe go in the benchmark.
**Kill test:** `am crash` + a native `kill -SEGV` on a test app are both reported with the right pid and top frame.

### 5. `watch`: one NDJSON device event stream — new #62

**Problem.** "Did the app crash / did the screen change / is the activity up?" is answered today by polling `dumpsys
window` (51,829 B per poll [M]) or `logcat -d`.
**Mechanism.** One device process follows `logcat -b events,crash` (plus optional `-s TAG -e RE`) and turns lines into
typed events; the event log already carries what is needed: on the emulator `wm_on_resume_called`,
`wm_set_resumed_activity`, `wm_on_top_resumed_gained_called`, `am_proc_start`, `am_proc_died`, `notification_enqueue`,
`battery_level` were all present [M]; `am_crash` (30039), `am_anr` (30008), `am_proc_died` (30011), `am_proc_start`
(30014) are defined with their fields in `frameworks/base/services/core/java/com/android/server/am/EventLogTags.logtags`
and `wm_set_resumed_activity` (30043) in `…/server/wm/EventLogTags.logtags` [C, android-17.0.0_r2]; no crash or ANR
happened during the probe, so those two were not seen live. Crash events from the `crash`
buffer; ANR from `am_anr`; package changes from `pm` events or the agent's poll; thermal from `cmd battery get temp` on
change. Output: `{"seq":41,"t":…,"kind":"activity","pkg":"…","activity":"…"}`. In `serve`/MCP it is a subscription;
in the CLI it needs `--timeout` or `--count` (#48).
**Correct.** Stock recipe = the polling loop; verification = the same set of transitions on a scripted app flow.
**Risks:** event-log formats change by release → parse defensively and pass unknown lines as `kind:"raw"`; log
buffer overrun under load → report `dropped`. **Cost:** M.
**Wow:** "know the instant an app crashes or a screen changes: ~100 B per event, pushed, instead of 52 KB per poll".
**Kill test:** on a scripted 20-step flow with one injected crash, `watch` reports every activity change and the crash
with ≤ 200 ms latency, and zero false events.

### 6. `checkpoint` / `restore` / `prep` — new #63 (absorbs #34's save/restore)

**Problem.** Test and benchmark runs change device state (animations, stay-awake, permissions, locale, demo status
bar) and often never put it back; the next session inherits a dirty device. Stock has no notion of undo.
**Mechanism.** `adb2 prep --animations off --stay-awake --demo-mode --json` records every value it changes before it
changes it; `adb2 checkpoint save NAME [--settings global,secure,system] [--perms PKG] [--appops PKG]` and `restore
NAME` replay the inverse and verify. Per part, what the shell uid can do (no root):
settings get/put (the Shell package holds WRITE_SECURE_SETTINGS, `frameworks/base/packages/Shell/AndroidManifest.xml:160`
at android-17.0.0_r2;
LeziBook's QA script already runs `settings put secure …` as shell [C]) — yes; runtime permissions `pm grant/revoke` and `cmd appops` —
yes; `svc power stayon` — yes; SystemUI demo mode via `settings put global sysui_demo_allowed 1` + broadcast — yes
[C: `frameworks/base/packages/SystemUI/docs/demo_mode.md` lines 8, 74 at android-17.0.0_r2]; app data — only reset (`pm clear`), restore needs `run-as`
(debuggable app) or root; device time — root or emulator only [E]; system locale — unverified [E].
On emulators the whole-device backend is `emu avd snapshot save/load` (fast, complete).
**Correct.** `restore` re-reads every value and reports `verified: n/n`. **Risks:** a value changed by someone else
between save and restore → report a conflict, do not overwrite silently. **Cost:** M.
**Wow:** "left the device exactly as found: 23 values restored, 23 verified" [E].
**Kill test:** prep → trial → restore on emulator and phone leaves `settings list global/secure/system` and the
permission dump byte-identical (`cmp`) to before.

### 7. `perf`: frames, CPU and memory for every app type — new #66

**Problem.** "Did this change make it janky / slower / hotter?" Stock answers per app type differ: `dumpsys gfxinfo
<pkg> reset` then `framestats` (HWUI only: Views and Compose), `dumpsys meminfo <pkg>` and `top -n 1` per sample, and
for Flutter the Dart VM service through DevTools. An agent runs 3–5 calls per sample and reads kilobytes of text per
call (`meminfo` and `gfxinfo` sizes not measured here [E]).
**Mechanism.** One backend for all app types: the on-device `perfetto` CLI with a small config —
`android.surfaceflinger.frametimeline` (Android 12+; "SurfaceViews are currently not supported" yet [C:
perfetto.dev/docs/data-sources/frametimeline]), scheduling, process memory counters, battery/thermal counters — pulled
and reduced on the host by `trace_processor` (an extra host binary, downloaded once and pinned by hash) to ≤ 1k tokens:
jank %, frame-time p50/p90/p99, CPU per thread group, memory high-water. Fast path for Views/Compose: `gfxinfo
framestats`. Flutter add-on: Dart VM service timeline (#70). `trial --trace` reuses it.
**Correct.** Stock recipe = the `gfxinfo` / `meminfo` / `top` calls (HWUI apps only); on Views/Compose fixtures frame
counts and jank must agree with `gfxinfo` within 5%. For app types without frame data the result says `frames: null,
reason`, never zero. **Risks:** trace overhead (measure frame p90 with trace on vs off); traces can hold other apps'
data (keep them local, summary only by default); FrameTimeline gaps on `SurfaceView` (games). **Cost:** M.
**Wow:** "jank %, CPU and memory for a 30 s run in one call and ≤ 1k tokens, for native, Compose and Flutter apps
alike" [E]. **Kill test:** the four fixtures (Settings, a Compose sample, a Flutter profile build, a SurfaceView
sample) each give frame data or an explicit `null` with a reason; agreement with `gfxinfo` within 5% on the first two.

### 8. `lease`: one device lock across sessions and hosts — new #64

**Problem.** LeziBook's lock is a directory per serial under the user's home (atomic `mkdir`, an `info` file,
TTL 2 h, stale when the pid is gone) [C: its device-lock library, read 2026-12-21]. It works on one host. WSL2 and Windows are two
hosts sharing the same emulators, so a host-side lock does not cover both, and "pid gone" cannot be checked across
them. A session held a phone ~4 h (#17).
**Mechanism (options, compared).**
| Where the lock lives | Atomic | Released when the holder dies | Cross-host | Verdict |
|---|---|---|---|---|
| host dir (today) | yes (mkdir) | TTL / local pid only | no | baseline |
| device: `mkdir /data/local/tmp/.adb2/lease` + info | yes (mkdir on device) | TTL only | yes | fallback route |
| device: resident agent binds abstract socket `@adb2-lease`, holder keeps a connection | yes (bind) | **yes**, when the holder's adb connection drops | yes | **preferred** (needs #59) |
`adb2 lease take SERIAL --task T --ttl 2h --json` → `{held_by, until}`; every other adb2 command on a leased device
by another holder fails fast with `kind: busy`, `next: "held by X (task) until T"` unless `--ignore-lease`.
**Correct.** Not a stock-recipe helper (stock has no lock); its test is a race: two processes on different server
ports taking the same device 1,000× → exactly one winner each time. **Risks:** stock adb and other tools ignore the
lease (advisory only, said loudly); clock skew → use device uptime for TTL. **Cost:** M.
**Wow:** "two hosts, one phone, zero collisions; busy errors say who and until when".
**Kill test:** the 1,000-round race above, plus holder kill → next take succeeds within 1 s.

### 9. `doctor` — new #65

**Problem.** "offline", "unauthorized", a device seen by one server and not the other, `adb server version (41)
doesn't match this client`, emulators listed twice: LeziBook's WSL2 setup hits these (PLAN §7). Stock prints the
symptom, not the cause.
**Mechanism.** `adb2 doctor [--fix] --json` checks: which server answers (port, `ADB_SERVER_SOCKET`, version, who
listens on 5037 — WSL side or Windows side), host key vs the device's `unauthorized` state, transports per server,
emulator console reachability, USB visibility in WSL (usbipd), clock skew, free `/data`. Each finding:
`{kind, evidence, next, fixable}`; `--fix` only does reversible things (restart *our* server, reconnect) and lists them
first (`--dry-run`).
**Correct.** Read-only by default. **Risks:** must never kill a server it did not start (shared machine rule).
**Cost:** S–M per check; start with the 5 most common.
**Wow:** "why is my device offline? → one call: cause, evidence, the exact next command".
**Kill test:** 6 seeded faults (wrong port, version mismatch, revoked key, emulator on an unscanned port, stopped
emulator, two servers) are each diagnosed with the right `kind`.

## 3b. Frames, debugging and data for every app type

- **Frames/jank.** `dumpsys gfxinfo <pkg> framestats` (+ `reset`) reports HWUI frames, so it covers Views and Compose;
  Flutter and games draw on their own surface and are expected to be missing or partial there [E, to verify with a
  Flutter APK]. The app-type-neutral sources are SurfaceFlinger (`dumpsys SurfaceFlinger --timestats`, `--latency
  <layer>`) and **Perfetto** (on-device `perfetto` CLI with a config; FrameTimeline, CPU scheduling, memory counters in
  one trace; `trace_processor` on the host turns it into a compact summary). Verdict: Perfetto is the common backend
  for `perf` (#66) and `trial --trace`; `gfxinfo` is the cheap HWUI-only fast path; the Dart VM service timeline (found
  through the `flutter`-tagged "VM service is listening on …" log line + `adb forward`) is the Flutter add-on.
- **Debugging.** For Kotlin/Java debuggable apps JDWP matters again (`adb jdwp`, thread lists, breakpoints), but the
  high-value, agent-shaped pieces need no custom JDWP client: `am dumpheap <pid> <file>` + pull + a host-side summary
  (top classes by retained size), `am profile start/stop`, and Perfetto's Java heap/callstack sampling. Verdict:
  **adapt** — `heap` and `profile` helpers first; a JDWP thread-dump/exception-breakpoint client later, only if a
  consumer asks. Flutter: the Dart VM service bridge plays the same role.
- **Data inspection and in-app agent (debuggable apps).** `run-as <pkg> cat databases/x.db` (Room/SQLite),
  `shared_prefs/*.xml`, `files/datastore/*.preferences_pb` (DataStore) streamed to the host and decoded there (SQLite
  library, protobuf). Better: SELinux explicitly lets `run-as` exec binaries copied into the app's home and read and
  ptrace the debuggable app's processes — "The ability to call exec() on files in the apps home directories when using
  run-as on a debuggable app. Used to run lldb/ndk-gdb/simpleperf" (`allow runas_app app_data_file:file
  execute_no_trans`, plus `r_dir_file(runas_app, untrusted_app_all)` and `ptrace`) [C:
  `system/sepolicy/private/runas_app.te:8-17` at android-17.0.0_r2]. So adb2-agent can run **as the app** for
  debuggable builds: live SQLite/prefs reads, the app's `/proc/<pid>/smaps`, file watching, without root. Not verified
  on a device in this session [E]. Verdict: **adopt** for debuggable apps (a `run-as` agent mode in #70); release
  builds keep the shell-uid limits. Same files serve Flutter plugins (sqflite, shared_preferences).

## 3c. The Gemini list, judged

User asked (2026-12-21) to judge a feature list suggested by another AI under the same frame. Verdicts:

| Item | Stock today | Evidence | Verdict |
|---|---|---|---|
| Delta sync with rolling checksums | `adb push --sync` skips by **timestamp** only (`adb help`) | whole-file hash-skip is already #41/M6; block-level delta pays only for large files that change a little (DBs, assets) — rare in test loops [E] | **adapt**: whole-file hash-skip first (#41); rolling-checksum delta only with a measured consumer case |
| tar + zstd stream for many small files | push uses one sync connection with up to 128 deferred acks (`client/file_sync_client.cpp:811-816`) and compression `Any` by default (`client/commandline.cpp:2022`) [C, android-17.0.0_r2]; 1000 × 4 KiB took 215 ms on the emulator (PLAN §1 [M]) | the per-file cost is already pipelined; a tar stream saves per-file stat/ack round trips, gain unmeasured [E] | **probe before building** (#41's benchmark: tar via `exec:` vs push on emulator **and USB**, where round trips cost more) |
| Live directory mirroring (`notify`) | none | useful for hot-reload of assets in native and Flutter dev loops; not an agent/test-loop need | **defer** (an opt-in `sync --watch` on top of #41) |
| Reverse tethering (gnirehtet-style) | `adb reverse tcp:…` covers "device reaches a host server"; full tethering needs a VPN app | needs an installed VpnService app and user consent — outside adb2's no-install model | **reject** for adb2 core; `adb reverse` management stays in #42 |
| Stream multiplexing over one channel (yamux/QUIC) | adb already multiplexes: every stream is `A_OPEN`/`A_WRTE`/`A_CLSE` with local/remote ids on one transport (`adb.h:44-49`) [C] | a second mux inside one adb stream adds framing, not capacity; the resident agent (#56/#59) already multiplexes its own RPCs | **reject** (already have it twice) |
| SOCKS5/HTTP proxy + network shaping | `settings put global http_proxy host:port` + `adb reverse`; emulator console `network speed/delay` | shaping on a phone without root needs a VPN app [E]; proxy is a 2-call recipe | **adapt, small**: `net proxy on/off` helper with restore (fits #63's checkpoint); shaping emulator-only via `emu` |
| Telemetry 10–60 Hz from /proc, /sys | `top`/`dumpsys` per sample (a process per sample) | the shell uid could not read `/sys/class/power_supply/battery/temp` or `thermal_zone*/temp` (Permission denied) [M]; other apps' `smaps` need ptrace access (expected denied for shell [E]; allowed for a debuggable app via the run-as agent [C, `runas_app.te`]); `/proc/stat`, `/proc/<pid>/stat` are readable [E] | **adapt**: agent samples what shell may read (`/proc/stat`, per-pid stat/statm, `cmd battery get temp` at low rate) into NDJSON/binary frames; Perfetto (#66) for the rest |
| Logcat engine on the binary log (multi-regex, stack grouping, anomalies) | `logcat` text + host grep | the shell uid is in group `log` [M, `id`]; the agent can read `logdr` directly and group stack traces; the token win is the summary (1.35 MB → 1.6 KB [M]) | **adopt** inside #40 (summary/grouping) and #62 (stream); "anomaly detection" = counts vs a baseline, not ML |
| Frame-time / jank monitor | `dumpsys gfxinfo` text | HWUI-only (§3b) | **adapt** as #66 on Perfetto/SurfaceFlinger |
| Async orchestrator for 20–50 devices without child processes | shell loops | that is M7 / `-s all` (#42) on tokio over the adb server | **adopt** (already #42) |
| Direct USB via rusb/nusb | — | only one process may claim a USB interface; the adb server holds it, so a direct client fights stock adb, Android Studio and Flutter (PLAN §3, ADR-0001) | **reject** for now (M9 stays optional, phase 5) |
| On-device CV (template match, pixel checks, small ONNX) | screencap → host → analyse | the shell uid can capture raw frames (63–69 ms on the emulator, PLAN §1 [M]); pixel checks / "is it black" / region hash on device avoid the 0.6–1.7 s PNG path; ONNX adds MBs to the agent | **adapt**: pixel/region-hash/black-frame checks on device (#36, `wait screen-stable`); ONNX **reject** for core; the main use is games/`SurfaceView` where there is no UI tree |
| Raw input record/replay (`getevent`/`sendevent`) | `input tap/swipe` | shell is in group `input` [M, `id`]; raw replay is device- and resolution-specific | **adapt later** (M8 record/replay), semantic replay via `observe` ids first |
| Live SQLite/SharedPreferences inspector via run-as | `run-as pkg cat …` by hand | `runas_app.te` allows exec from the app home and reading the app's processes [C] (§3b) | **adopt** for debuggable apps: agent in run-as mode (#70) |
| Custom JDWP client | `adb jdwp`, Android Studio | §3b | **adapt** (heap/profile helpers first) |
| Single static binary with TUI/Web UI | — | adb2 is already one binary; a TUI/Web UI serves humans, not agents | **reject** for now (the site + JSON are the UI) |
| Hybrid: Rust agent + tiny .dex via `app_process` over a local socket | — | this is PLAN §3's architecture (adb2-agent + dex helper, M4/M5) | **adopt** (already the plan) |

## 4. The agent loop, stock vs adb2

Task: open Settings, go to "Network & internet", verify "Airplane mode" is off, report any crash.

| | adb processes / calls | wall | tokens the agent reads |
|---|---:|---:|---:|
| stock (`agent_loop_stock.py`, 3 rounds) | 9 processes | 5.8–6.4 s [M] | ≈27.3k (109 KB) as run; ≈14.4k if `dumpsys window` is grepped [M] |
| adb2 CLI: `app start --wait-ui "Network"`, `tap --text "Network & internet" --observe`, `observe --fields focus,crashes` | 3 processes | ≈ stock with the dump backend (two ~2 s UI dumps dominate) [E]; < 1 s needs M4 [E] | ≈0.4k (1,692 B of compact output from the same dumps [M] + JSON envelope [E]) |
| adb2 in `serve` / `adb2 mcp` | 3 requests, 0 spawns | same device time; −~15 ms per step client overhead [M, PLAN §1] | same ≈0.4k |

The honest point: on this task adb2 wins **tokens (≈34× against a careful stock agent) and calls (3×)** now, and wall time only once the warm UI
backend (M4) lands.

## 5. Ranked roadmap (slots into epic #43)

| Rank | Build | Ticket(s) | Depends on | App types covered | Expected win | Measured so far | Risk | Cost |
|---|---|---|---|---|---|---|---|---|
| 1 | `trial` + `wait log/gone/cool` (stock-route script first) | #39, #35 | #31 | all (log marker, process, temperature are app-agnostic) | 15→1 processes; real trial ≈153→1; marker lag 0–1 s → ≈0.1 s | stand-in [M]: 15 → 1 processes, ≈0.1 s marker → answer | low (device-side restore) | M |
| 2 | `observe` compact view + ids + diff (backend a) | #37 | — | Views ✓, Compose ✓ (semantics; `testTag` only as `resource-id` with `testTagsAsResourceId`), Flutter ✓ (semantics as `content-desc`), React Native ✓ (accessibility props) [E], WebView partial [E], games/`SurfaceView` ✗ (screenshot fallback) | tokens 32× per look, ≈34× per loop | bytes [M], native app | low | S |
| 3 | `help --json` + `next` hints, then `adb2 mcp` | #33, #61 | serve | all | 0 docs, 0 spawns per step | — | low | S–M |
| 4 | crash bundle + log summary | #40 | — | Java/Kotlin (`AndroidRuntime` FATAL EXCEPTION, `am_crash`), native (tombstone via dropbox), ANR (`am_anr`, dropbox `data_app_anr`), Flutter/Dart (`E/flutter` unhandled exceptions), RN (`ReactNativeJS`) | "anything wrong?" in ≈0.4k tokens | bytes [M] | low | S |
| 5 | `watch` event stream | #62 | #48 | all (system event log) | push instead of 52 KB polls | event tags present [M] | medium (formats) | M |
| 6 | `prep` / `checkpoint` / `restore` | #63, #34 | — | all | clean device after every run | — | medium | M |
| 7 | `perf`: Perfetto-backed frame/CPU/memory summary | new #66 | — | all via SurfaceFlinger/FrameTimeline + CPU/mem; HWUI detail (`gfxinfo framestats`) for Views/Compose; Dart VM service timeline as a Flutter add-on | jank and CPU numbers per trial without host polling | — | medium | M |
| 8 | `lease` (device-held, agent socket) | #64 | #59 | all | zero collisions across hosts | — | medium | M |
| 9 | `doctor` | #65 | — | all | minutes of folklore → 1 call | — | low | S–M |

Native-app coverage was probed only with AOSP Settings; a tiny Compose sample and a Flutter APK are the first fixtures
for #37 and #66.

Build first: **#39/#35 on the stock-route script** (it needs no agent work and LeziBook can use it at once), then
**#37 backend (a)** (pure host-side compaction, biggest token win), then **#33 → #61**.

## 6. Open questions (to probe before the ticket that needs them)

- Does a warm UiAutomation helper coexist with `uiautomator dump` and with `flutter test integration_test`? (#37 b)
- Battery temp vs skin/SoC temp on the USB phone: which one tracks throttling for LeziBook's RTF numbers? (#35)
- Which event-log tags carry ANR and package changes on Android 15 (the A32) vs 17? (#62)
- Does `gfxinfo framestats` show Flutter frames at all, and does FrameTimeline cover Flutter and `SurfaceView` games? (#66)
- Is another app's `/proc/<pid>/smaps` readable by shell, and which `/proc` files are? (telemetry)
- Does a Compose app without `testTagsAsResourceId` expose enough labels for `observe`? (#37)
- Can the shell uid change the system locale on 15/17 without root? (#63)

## 7. Probes (committed)

`bench/probes/beyond-adb/`: `trial_probe.py` + `trial_device.sh` (trial loop A/B), `agent_loop_stock.py` (stock agent
loop), `capture_tokens.sh` (stock answers + sizes), `compact_ui.py` (UI compaction and diff), `log_summary.py` (log
summary). Results and notes: `bench/results/beyond-adb/20261221-014005/`.
