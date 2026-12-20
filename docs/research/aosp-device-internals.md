# AOSP device internals: what adb's commands really do on the device, and the fastest correct way for adb2 (researched 2026-12-21)

Refs #43. Scope: the **device side**. That covers what `screencap`, `uiautomator`, `input`, `am`, `pm`, `settings`, `dumpsys`,
`getprop`, `logcat`, `run-as`, `perfetto` and `getevent` do once adbd has started them, what the `shell` uid may touch, and which
mechanism each adb2 helper should use. adb's own client, server and adbd are covered in `docs/research/aosp-adb-internals.md`
(a separate note, written in parallel). `abb`/`abb_exec` mechanics are not repeated here; see that note,
`docs/research/bulk-and-framework.md` (branch `research/bulk-and-framework`) and #57.

**Sources.** AOSP at tag `android-17.0.0_r2`, shallow clones. Each path is prefixed with its project:
`frameworks_base/` = `platform/frameworks/base`, `frameworks_native/` = `platform/frameworks/native`,
`system_core/`, `system_logging/`, `system_sepolicy/` (= `platform/system/sepolicy`). A `path:line` is a line at that tag.
Files from projects that are not cloned (bionic) were fetched from
`https://android.googlesource.com/<project>/+/refs/tags/android-17.0.0_r2/<file>` and are marked *(fetched)*.
**Labels.** [C] cited (source line given), [M] measured (saved run given), [E] estimate or inference. This note takes
**no new measurements**: no device was used. Every cost is stated as a count of processes, binder calls and waits. Any
millisecond figure comes from an existing saved run and is labelled with it.
**Not verifiable from these sources** (marked "needs device probe"): kernel checks (ptrace access mode for
`/proc/<pid>/*`, `hidepid`), ART's hidden-API enforcement, OEM sepolicy, and anything only true before Android 17. The
Android 10–16 caveats are given only where an older tag was fetched or the change is dated in the source; the rest are [E].

Related notes, not repeated here: `docs/research/screen-ui.md` (branch `research/screen-ui`: the resident UiAutomation helper
and the encoder probes), `docs/research/beyond-adb.md` (branch `research/beyond-adb`: helper ranking),
`docs/research/call-latency.md` and `docs/research/agent-cold-start.md` (main: per-call cost and the resident agent).

## Top 10 findings

1. **`uiautomator dump` has a 1-second floor on every call, by construction, and fails on apps that never go idle.**
   `DumpCommand` builds a new `UiAutomation` on each call and then calls `waitForIdle(1000, 10000)`. A fresh
   `UiAutomation` sets `mLastEventTimeMillis = now`, so "idle" (1 s with no accessibility event) cannot happen in under
   1 s. On an app that animates all the time (games, spinners, Flutter/Compose infinite animations), it prints
   `ERROR: could not get idle state.` after 10 s and dumps nothing. A resident connection measures idle from the *last
   event it saw*, so it can answer at once. §1.2.
2. **While any UiAutomation is connected, every app sees accessibility as enabled.** `AccessibilityUserState` sets
   `STATE_FLAG_ACCESSIBILITY_ENABLED` for all clients when a UiAutomation can introspect. Compose, Flutter and Views then
   build and send semantics/accessibility events. So a resident UI helper **changes app behaviour and cost** while it
   is attached. `perf` (#66) and `trial` (#39) must detach it, or record that it was attached. Only one UiAutomation may
   exist system-wide. A second one (for example from `am instrument`) throws `already registered`, so the helper must
   yield. §1.2.
3. **`screencap` spends its time in a quality-100 encoder, not in capture.** The capture is one binder call to
   SurfaceFlinger (`captureDisplayById`, open to uid shell) plus a fence wait. Encoding is `ABitmap_compress…(…, 100, …)`.
   Raw mode writes a 16-byte header and then calls `write()` once **per row**. `screencap -p <file>` also forks
   `am broadcast` (sh → cmd → system_server) for the media scanner and waits for it. Use stdout, never a file. §1.1.
4. **`input text` cannot type non-ASCII text, and every key waits for the app.** The text goes through
   `KeyCharacterMap.load(VIRTUAL_KEYBOARD).getEvents()`, which has no mapping for characters such as Vietnamese
   diacritics. Every key is injected with `INJECT_INPUT_EVENT_MODE_WAIT_FOR_FINISH`, because `INJECT_SYNC = false` is
   passed as `async=false`. `input tap` is two synchronous injections, and `swipe` injects at 120 Hz with `Thread.sleep`.
   The correct routes for any text are accessibility `ACTION_SET_TEXT` (Views and Compose) or the clipboard plus paste. §1.3.
5. **`am start -W` waits for "windows drawn" (the first frame), not for content.** It blocks a system_server thread on
   `mGlobalLock.wait()` until `ActivityRecord.onWindowsDrawn` or the idle timeout. `TotalTime` is `windowsDrawnDelayMs`,
   the same number as the `Displayed …` log line and event `wm_activity_launch_time`. `-S` force-stops the app and then
   sleeps **250 ms**. "App is ready" needs another signal (`reportFullyDrawn`, a log marker or UI text). §1.4.
6. **`pm grant --all-permissions <pkg>` grants every requested runtime permission in one call**, and AMS has
   `clearApplicationUserDataWithoutPermissionReset`. Together they collapse #38's "clear + 300–2500 re-grant processes"
   into one or two binder calls. The shell uid holds `GRANT_RUNTIME_PERMISSIONS` and `CLEAR_APP_USER_DATA`. §1.5.
7. **`am`, `pm`, `settings`, `input` and `wm` are two-line `sh` scripts around `cmd <service>`** (only `am instrument`
   starts `app_process`). One call costs: adbd fork → `sh -c` → `sh <script>` → fork `cmd` → `checkService` + the
   `shellCommand` binder transaction. The service runs the command on its own binder thread. `settings list <ns>`
   returns a whole namespace in one call, so a checkpoint of all settings is 3 calls, not N. §1.6, §1.5.
8. **System properties can be read and *waited on* with no process at all.** bionic's `__system_property_wait`
   (API 26+) blocks on a property's serial. It gives `wait boot` and `wait prop` push semantics inside the resident agent,
   with zero forks. The agent may read only the property contexts that `shell` may read under SELinux. §1.8.
9. **Push-based event sources exist for the shell uid, so `watch` (#62) needs no polling.** The shell uid holds
   `SET_ACTIVITY_WATCHER`. That gives `IProcessObserver` (process start and death, foreground changes, with many
   subscribers) and `IActivityController` (crash and ANR callbacks, but **a single slot** that `am monitor` and monkey
   also use, so avoid it). The logd `events` buffer carries `am_proc_start`, `am_crash`, `am_anr` and
   `wm_activity_launch_time` as binary events. `logcat -b crash` carries Java `FATAL EXCEPTION` and native crash dumps. §1.9, §3.
10. **logd filters only by log buffer, pid, start time and tail count. Tag and priority filtering is client-side.**
    So `logcat -s Tag` still moves the whole stream out of logd. An agent that reads `logdr` itself (see §1.9 for what
    the shell uid may do) can filter and summarise on the device. That is the basis of `logcat --pkg/--until` (#40),
    crash triage and log-marker waits.

## 1. How each common command really runs on the device

Every `adb shell <cmd>` starts the same way: adbd forks a shell-uid process and `sh -c` runs the command line (the adbd side
is in `aosp-adb-internals.md`). That process carries adbd's supplementary groups: `AID_LOG`, `AID_INPUT`, `AID_READPROC`,
`AID_READTRACEFS`, `AID_UHID` and others (`packages_modules_adb/daemon/main.cpp:103-123`). The rows below start *after*
that fork. "Binder call" means one synchronous transaction.

### 1.1 `screencap`

| Step | What happens | Source [C] |
|---|---|---|
| Find displays | `SurfaceComposerClient::getPhysicalDisplayIds()`, one binder call to SurfaceFlinger | `frameworks_base/cmds/screencap/screencap.cpp:276-277` |
| Options | `-a` (all displays), `-p`, `-j`, `-d <id>`, `--preserve-display-colors`, `--require-dpu` | `screencap.cpp:291`, `:89-96` |
| Display choice | With no `-d` and more than one display, it takes the first one and **warns that the choice is not stable**. Agents on foldables, or with a cast display attached, must pass `-d` | `screencap.cpp:383-389` |
| Capture | `ScreenshotClient::captureDisplay(...)`, then `SyncScreenCaptureListener::waitForResults()`. One binder call, plus a GPU composition and a fence wait | `frameworks_base/cmds/screencap/screencap_utils.cpp:25-28` |
| Permission | `captureDisplayById` lets uid `AID_SHELL` through on the uid alone | `frameworks_native/services/surfaceflinger/SurfaceFlinger.cpp:11039` |
| Secure windows | `isSecure = args.secureLayerMode == SecureLayerMode::Capture`. screencap never sets that mode, so `FLAG_SECURE` layers come out **black** | `SurfaceFlinger.cpp:8898` |
| Encode | `ABitmap_compressWithGainmap(..., *format, 100, ...)`: PNG or JPEG at **quality 100** on the device CPU | `screencap.cpp:229-230` |
| Raw (no `-p`/`-j`) | A 16-byte header (w, h, format, dataspace), then **one `write()` per row** | `screencap.cpp:252-259` |
| File target | If a filename is given, `notifyMediaScanner` forks `am broadcast -a MEDIA_SCANNER_SCAN_FILE` and `wait()`s for it. That is a second sh → `cmd activity` → system_server round trip | `screencap.cpp:124-149`, `:242-243` |

Cost model: 1 exec of a native binary, about 3 binder calls, 1 GPU capture, then the encode, which dominates ("PNG encoding
takes ~550 ms" [M, PLAN §1]). Consequences for #36:
- Always stream to stdout (`exec-out screencap`). Writing to `/sdcard` and pulling the file adds the media-scanner round trip
  and a sync pull [C].
- Raw capture plus host-side encoding (or lz4/zstd on the wire) avoids the quality-100 encoder entirely. That is the
  screen-ui result. The per-row `write()` (2,400 syscalls for a 1080×2400 frame) is a reason to capture in a helper that
  writes the whole buffer at once [E].
- A black frame has three causes, and #36 must tell them apart:
  1. `FLAG_SECURE` content. This is by design (the `isSecure` line above). Report it as `secure`; never try to get around it.
  2. The screen is off.
  3. The frame was captured before the first draw. Only this one is worth a retry.

  `FLAG_SECURE` can be read from the window flags in `dumpsys window` [E: exact field to be confirmed on a device].
- `-j` (JPEG) only exists from android-16.0.0_r1 (see screen-ui.md). Feature-detect it before use.

### 1.2 `uiautomator dump`

| Step | What happens | Source [C] |
|---|---|---|
| Launcher | `uiautomator` is a shell script. It sets `ANDROID_DATA=/data/local/tmp` (so the dalvik-cache lives there) and runs `app_process` with `uiautomator.jar` on the classpath. That is **a JVM start on every call** | `frameworks_base/cmds/uiautomator/cmds/uiautomator/uiautomator.sh` (the `run_base` and `CLASSPATH=` lines) |
| Connect | `new UiAutomationShellWrapper()`, then `connect()`: a new `HandlerThread` and `new UiAutomation(...)`, which registers a UiTestAutomationService with system_server | `frameworks_base/cmds/uiautomator/cmds/uiautomator/src/com/android/commands/uiautomator/DumpCommand.java:77-78`; `frameworks_base/cmds/uiautomator/library/testrunner-src/com/android/uiautomator/core/UiAutomationShellWrapper.java:28-35` |
| Single slot | A second registration throws `UiAutomationService … already registered!` | `frameworks_base/services/accessibility/java/com/android/server/accessibility/UiAutomationManager.java:127-129` |
| Idle wait | `uiAutomation.waitForIdle(1000, 1000 * 10)` | `DumpCommand.java:91` |
| Why it takes at least 1 s | On the first call, `mLastEventTimeMillis = startTimeMillis`. The wait returns only when `now - mLastEventTimeMillis ≥ idleTimeout`, so a fresh connection always waits the full 1000 ms. Each later event moves the mark (`Math.max(mLastEventTimeMillis, event.getEventTime())`) | `frameworks_base/core/java/android/app/UiAutomation.java:1218-1250`, `:1225`, `:2026` |
| Never idle | After 10 s: `TimeoutException`, then `ERROR: could not get idle state.`, and **no dump** | `DumpCommand.java:114-116` |
| Walk | `getRootInActiveWindow()`, then a recursive walk that serialises 18 attributes per node. Alternatively `--windows`, which is not in the help text and dumps the windows of every display. Only children with `isVisibleToUser()` are kept | `DumpCommand.java:70-71`, `:92-112`; `frameworks_base/cmds/uiautomator/library/core-src/com/android/uiautomator/core/AccessibilityNodeInfoDumper.java:201-227` |
| IPC per node | Nodes are fetched from the app's UI thread with prefetching, at most `MAX_NUMBER_OF_PREFETCHED_NODES = 50` per request. A tree of N nodes therefore takes about N/50 round trips into the app, and each one runs on the app's main thread | `frameworks_base/core/java/android/view/accessibility/AccessibilityNodeInfo.java:236` |
| Output | Written to `/sdcard/window_dump.xml` by default, so the caller needs a second `cat` or pull | `DumpCommand.java:41-42` |

Two system-wide side effects matter more than the speed.

**Accessibility turns on for every app while any UiAutomation is connected.**
- `getClientStateLocked(uiAutomationCanIntrospect, …)` sets `STATE_FLAG_ACCESSIBILITY_ENABLED` whenever
  `uiAutomationCanIntrospect` is true (`frameworks_base/services/accessibility/java/com/android/server/accessibility/AccessibilityUserState.java:462-468`).
- The caller passes `UiAutomationManager.canIntrospect()` (`AccessibilityManagerService.java:3109-3112`), which is
  `mUiAutomationService != null` (`UiAutomationManager.java:217-218`).
- Views then send accessibility events, and Compose and Flutter build their semantics trees [E: framework-external]. So a
  resident UI helper changes what a benchmark measures.
- The way out is `UiAutomation.FLAG_DONT_USE_ACCESSIBILITY` (`UiAutomation.java:190`). Per its doc it "would keep the
  connection disconnected and not to register UiAutomation service" (`UiAutomation.java:351-353`). The result is an
  input-and-screenshot-only connection that leaves accessibility off. A helper therefore needs **two modes**: tree mode
  (registered) and act mode (`FLAG_DONT_USE_ACCESSIBILITY`).

**Conflict with instrumentation.**
- Espresso and UiAutomator tests started with `am instrument` connect their own UiAutomation. While adb2's helper holds the
  slot, the test fails with `already registered`.
- Rule for #37: hold tree mode only while a UI op runs, or drop it after an idle TTL.
- Before `trial`, `perf` or `am instrument`, disconnect and report `ui_helper: detached`.

Result for #37, with the screen-ui note: a resident `app_process` helper with one long-lived UiAutomation removes both the
JVM start and the 1 s floor.
- It keeps the event clock, so "idle" means "no event for X ms since the last *real* event".
- On a never-idle app it can still return a tree, by using its own bounded stability rule (same tree hash twice) instead of
  `waitForIdle`.

### 1.3 `input tap / swipe / text / keyevent`

| Step | What happens | Source [C] |
|---|---|---|
| Wrapper | `/system/bin/input` is `#!/system/bin/sh` plus `cmd input "$@"`. There is no `exec`, so sh stays as the parent | `frameworks_base/cmds/input/input.sh:1-2` |
| Runs in | `InputShellCommand` inside system_server, on the binder thread that took the `shellCommand` call | `frameworks_base/services/core/java/com/android/server/input/InputShellCommand.java:140-141` |
| Motion mode | `INJECT_INPUT_EVENT_MODE_WAIT_FOR_FINISH`: each call returns only after the target window has *finished handling* the event | `InputShellCommand.java:240-242` |
| Key mode | `INJECT_SYNC = false` is passed as `async`, and `async ? ASYNC : WAIT_FOR_FINISH` then picks **WAIT_FOR_FINISH** | `InputShellCommand.java:91`, `:146-150`, `:402` |
| Timeout | Each injection waits up to `INJECTION_TIMEOUT_MILLIS = 30 * 1000` | `frameworks_base/services/core/java/com/android/server/input/InputManagerService.java:424`, `:1111` |
| tap | DOWN and UP with the **same timestamp**, as two synchronous injections | `InputShellCommand.java:492-497` |
| swipe | DOWN, then MOVEs at `SWIPE_EVENT_HZ_DEFAULT = 120` paced by `Thread.sleep`, then UP. Default duration 300 ms | `InputShellCommand.java:94`, `:509-550` |
| text | `%s` becomes a space; `KeyCharacterMap.load(VIRTUAL_KEYBOARD).getEvents(chars)`, then one synchronous injection per key event | `InputShellCommand.java:378-404` |
| non-ASCII | `getEvents` returns **null** when the characters cannot be produced from the key map, and the loop then dereferences `events.length` | `frameworks_base/core/java/android/view/KeyCharacterMap.java:693-701`; `InputShellCommand.java:397` |
| Permission | `injectInputEventToTarget` checks `INJECT_EVENTS`, which the shell package holds | `InputManagerService.java:1089-1094`; `frameworks_base/packages/Shell/AndroidManifest.xml:187` |

Consequences:
- **A tap returns once the app has consumed it, not once the UI has reacted.** "Tap, then wait for the screen to change"
  needs a separate wait (#37 `--stable`, #35).
- **`input text "Xin chào"` cannot work.** `à` is not in the virtual key map [C; the exact failure output needs a device
  probe]. The platform's own advice is `ACTION_MULTIPLE` key events (`KeyCharacterMap.java:687-689`). Practical routes that
  work for all app types:
  1. accessibility `ACTION_SET_TEXT` on the focused node (Views, Compose text fields, and Flutter fields that expose semantics);
  2. set the clipboard, then send `KEYCODE_PASTE`;
  3. an IME.

  Route 1 needs tree mode; route 2 needs only a dex helper [E]. #42's `input text` should try route 1, fall back to route 2
  for non-ASCII, and verify by reading the node's text back.
- **`input` cannot express precise or multi-pointer gestures.** Its gestures are paced by sleeps inside the system_server
  binder thread. A helper holding `UiAutomation.injectInputEvent` (`UiAutomation.java:951`, `:976`) can inject
  multi-pointer gestures with exact timestamps. That is the record/replay route (§3).

### 1.4 `am start / force-stop / instrument`

| Step | What happens | Source [C] |
|---|---|---|
| Wrapper | `am` runs `cmd activity "$@"`. The exception is `instrument`: it sets the top-app profile and **execs `app_process` with `am.jar`**, a JVM start | `frameworks_base/cmds/am/am.sh:3-10` |
| `-S` | `forceStopPackage(...)`, then **`Thread.sleep(250)`** before starting | `frameworks_base/services/core/java/com/android/server/am/ActivityManagerShellCommand.java:792-820` |
| `-W` | `startActivityAndWait(...)`. Without `-W`: `startActivityAsUserWithFeature(...)` | `ActivityManagerShellCommand.java:900-909` |
| What `-W` waits for | `waitResultIfNeeded` returns at once with `TotalTime 0` on `START_DELIVERED_TO_TOP`, or on task-to-front when the activity is already visible. Otherwise `waitActivityVisibleOrLaunched` loops on `mService.mGlobalLock.wait()` until the record leaves `mWaitingActivityLaunched` | `frameworks_base/services/core/java/com/android/server/wm/ActivityStarter.java:1108-1119`; `frameworks_base/services/core/java/com/android/server/wm/ActivityTaskSupervisor.java:626-641` |
| What releases it | `ActivityRecord.onWindowsDrawn()` calls `reportActivityLaunched(false, this, windowsDrawnDelayMs, launchState)`. The other path is the idle timeout (`activityIdleInternal(fromTimeout)`), which reports `INVALID_DELAY` | `frameworks_base/services/core/java/com/android/server/wm/ActivityRecord.java:6959-6972`; `ActivityTaskSupervisor.java:1530-1540` |
| Output | `Status: ok\|timeout`, `LaunchState`, `Activity`, `TotalTime` (= `windowsDrawnDelayMs`), `WaitTime` (wall time on the shell side), `Complete` | `ActivityManagerShellCommand.java:983-997` |
| Same number in logs | `logAppDisplayed` writes the event `wm_activity_launch_time` and logs `Displayed <component> for user N: +Xms` | `frameworks_base/services/core/java/com/android/server/wm/ActivityMetricsLogger.java:1557-1570` |
| force-stop | `runForceStop` calls `mInterface.forceStopPackage(pkg, userId)`, synchronously in system_server | `ActivityManagerShellCommand.java:2103-2115` |

Consequences:
- **`-W` means "first frame drawn by the started window"**, the same moment as the `Displayed` line.
  - Flutter draws its first frame (often a splash) long before the content is ready, and Compose and Views may show a
    skeleton first.
  - So `app run --ready` (#38) needs a second readiness signal: `reportFullyDrawn` (`ActivityMetricsLogger.java:1603`,
    logged as `Fully drawn …` at line 1694), a log marker (#35), or UI text.
- **Never use `-S`.** It adds a fixed 250 ms sleep. Run a separate `force-stop` (or #38's stop), then `am start -W`.
  [E: the source does not say why the sleep exists.]
- **`am instrument` is the only `am` verb that starts a JVM** on the shell side, on top of the test process.

### 1.5 `pm` (`cmd package`) and `settings` (`cmd settings`)

| Command | What happens | Source [C] |
|---|---|---|
| Wrappers | `pm` → `cmd package "$@"`, `settings` → `cmd settings "$@"`, `wm` → `cmd window "$@"` | `frameworks_base/cmds/pm/pm.sh:2`, `frameworks_base/cmds/settings/settings.sh:2`, `frameworks_base/cmds/wm/wm.sh:2` |
| `pm list packages` | `getInstalledPackages(flags, user)` over every package, filtered and printed in system_server | `frameworks_base/services/core/java/com/android/server/pm/PackageManagerShellCommand.java:1058-1167` |
| `pm clear` | `ActivityManager.getService().clearApplicationUserData(pkg, false, obs, user)`, then a wait on the observer. That call resets runtime permissions (`restorePregrantedPermissions = true`) | `PackageManagerShellCommand.java:2457-2500`; `frameworks_base/services/core/java/com/android/server/am/ActivityManagerService.java:4452-4455` |
| Clear without permission reset | `clearApplicationUserDataWithoutPermissionReset(...)` exists as a binder method, but no `pm` verb calls it. Clearing another package's data needs `CLEAR_APP_USER_DATA`, which the shell package holds | `ActivityManagerService.java:4458-4461`, `:4519-4527`; `frameworks_base/packages/Shell/AndroidManifest.xml:204` |
| `pm grant` | One permission per call, **or `--all-permissions`**, which grants every requested runtime permission of the package in one call (of every package if none is named), skipping failures | `PackageManagerShellCommand.java:2786-2848` |
| `pm install` | Session-based. With `-S <size>` or `-`, the APK streams from stdin straight into the session, with no `/data/local/tmp` copy | `PackageManagerShellCommand.java:168`, `:1693`, `:1856` |
| `settings get/put` | `SettingsService` calls the settings provider's `IContentProvider.call(CALL_METHOD_GET_<NS>, key)`. One key per invocation | `frameworks_base/packages/SettingsProvider/src/com/android/providers/settings/SettingsService.java:260-267`, `:350-369` |
| `settings list <ns>` | Every key of a namespace in one call | `SettingsService.java:325` |

Consequences:
- **#38 `app reset --keep`.** Today that is `pm clear` followed by N `pm grant` calls, each its own process chain. Two shorter
  routes:
  - one binder call: `clearApplicationUserDataWithoutPermissionReset` from a dex helper;
  - two shell calls: `pm clear`, then `pm grant --all-permissions <pkg>`.

  The second route grants *every* requested permission, not just the ones granted before. For an exact restore, snapshot
  first from `dumpsys package <pkg>` (the `granted=true` lines) [E]. `--all-permissions` must be feature-detected on older
  releases [E: not checked before 17].
- **#34/#63 checkpoint.** `settings list system|secure|global` captures the full settings state in 3 calls (or one `sh -c`
  with all three), not one call per key [C].

### 1.6 `cmd`, the wrappers, and where a command runs

What `cmd` (`frameworks_native/cmds/cmd/cmd.cpp`) does:
1. `sm->checkService(name)`, or `waitForService` with `-w`: one binder call to servicemanager (`cmd.cpp:205-218`).
2. `IBinder::shellCommand(service, in, out, err, args, cb, result)`: one transaction that **passes our stdin, stdout and
   stderr fds** to the service. The service then writes straight into adbd's pipe or pty (`cmd.cpp:230-238`).
3. `result->waitForResult()` for the exit code, which arrives through a `ResultReceiver` (`cmd.cpp:142-160`, `:258`).
4. File arguments are opened *by cmd* on the service's behalf, through `ShellCallback.openFile` with an SELinux check
   (`cmd.cpp:62-135`).

So `adb shell pm list packages` costs: adbd fork → `sh -c` → `sh /system/bin/pm` → fork+exec `cmd` → 2 binder calls. The
real work runs on a system_server binder thread.
- `abb_exec` skips the three processes; see `bulk-and-framework.md` F1/F2 and #57 for its exit-code caveat.
- A dex helper that already holds the `IBinder`s also skips `checkService`.
- Calling Java services over raw binder from Rust would need each service's AIDL transaction codes, which change from release
  to release [E]. Not a base to build on.

<!-- SECTION-1b -->
