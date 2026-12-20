# AOSP device internals: what adb's commands really do on the device, and the fastest correct way for adb2 (researched 2026-12-21)

Refs #43. Scope: the **device side**. That covers what `screencap`, `uiautomator`, `input`, `am`, `pm`, `settings`, `dumpsys`,
`getprop`, `logcat`, `run-as`, `perfetto` and `getevent` do once adbd has started them, what the `shell` uid may touch, and which
mechanism each adb2 helper should use. adb's own client, server and adbd are covered in `docs/research/aosp-adb-internals.md`
(a separate note, written in parallel). `abb`/`abb_exec` mechanics are not repeated here; see that note,
`docs/research/bulk-and-framework.md` (branch `research/bulk-and-framework`) and #57.

**Sources.** AOSP at tag `android-17.0.0_r2`, shallow clones. Each path is prefixed with its project:
`frameworks_base/` = `platform/frameworks/base`, `frameworks_native/` = `platform/frameworks/native`,
`system_core/`, `system_logging/`, `system_sepolicy/` (= `platform/system/sepolicy`). A `path:line` is a line at that tag.
A bare file name repeats the last full path given for it. Bare sepolicy names (`shell.te`, `domain.te`, `runas_app.te`,
`untrusted_app_all.te`, `genfs_contexts`, `file_contexts`, `seapp_contexts`, `mls`) mean `system_sepolicy/private/`;
`te_macros` and `file.te` mean `system_sepolicy/public/`. Every cited line was checked to exist at the tag (by script for full and bare paths, by hand for `:N` continuations),
and its text was read against the claim; four wrong lines were fixed that way.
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
   exist per user (the foreground user in practice). A second one (for example from `am instrument`) throws `already registered`, so the helper must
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
6. **`pm grant --all-permissions <pkg>` grants every requested runtime permission in one call.** Separately,
   `IActivityManager.clearApplicationUserData(pkg, keepState=true, …)` clears the app's data but **skips
   `resetRuntimePermissions`**. Despite its name, `clearApplicationUserDataWithoutPermissionReset` still resets
   permissions; only the pre-grants are not restored. These collapse #38's "clear + 300–2500 re-grant processes" into
   one binder call (from a dex helper) or two shell calls. The shell uid holds `GRANT_RUNTIME_PERMISSIONS` and
   `CLEAR_APP_USER_DATA`. §1.5.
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
| Secure windows | `isSecure = args.secureLayerMode == SecureLayerMode::Capture`. screencap never sets that mode, so `FLAG_SECURE` layers come out **black** | `SurfaceFlinger.cpp:8897` |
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
| Single slot | A second registration throws `UiAutomationService … already registered!`. The manager is looked up per user (`getUiAutomationManagerLocked(userId)`), so the slot is per user; for the foreground user it is one slot [C: `AccessibilityManagerService.java:1763-1765`] | `frameworks_base/services/accessibility/java/com/android/server/accessibility/UiAutomationManager.java:127-129` |
| Idle wait | `uiAutomation.waitForIdle(1000, 1000 * 10)` | `DumpCommand.java:91` |
| Why it takes at least 1 s | On the first call, `mLastEventTimeMillis = startTimeMillis`. The wait returns only when `now - mLastEventTimeMillis ≥ idleTimeout`, so a fresh connection always waits the full 1000 ms. Each later event moves the mark (`Math.max(mLastEventTimeMillis, event.getEventTime())`) | `frameworks_base/core/java/android/app/UiAutomation.java:1218-1250`, `:1225`, `:2026` |
| Never idle | After 10 s: `TimeoutException`, then `ERROR: could not get idle state.`, and **no dump** | `DumpCommand.java:114-116` |
| Walk | `getRootInActiveWindow()`, then a recursive walk that serialises 19 attributes per node. Alternatively `--windows`, which is not in the help text and dumps the windows of every display. Only children with `isVisibleToUser()` are kept | `DumpCommand.java:70-71`, `:92-112`; `frameworks_base/cmds/uiautomator/library/core-src/com/android/uiautomator/core/AccessibilityNodeInfoDumper.java:201-227` |
| IPC per node | Nodes are fetched from the app's UI thread with prefetching, at most `MAX_NUMBER_OF_PREFETCHED_NODES = 50` per request. [E] A tree of N nodes therefore takes about N/50 round trips into the app, each served on the app's main thread | `frameworks_base/core/java/android/view/accessibility/AccessibilityNodeInfo.java:236` |
| Output | Written to `/sdcard/window_dump.xml` by default, so the caller needs a second `cat` or pull | `DumpCommand.java:41-42` |

Two system-wide side effects matter more than the speed.

**Accessibility turns on for every app while any UiAutomation is connected.**
- `getClientStateLocked(uiAutomationCanIntrospect, …)` sets `STATE_FLAG_ACCESSIBILITY_ENABLED` whenever
  `uiAutomationCanIntrospect` is true (`frameworks_base/services/accessibility/java/com/android/server/accessibility/AccessibilityUserState.java:462-468`).
- The caller passes `UiAutomationManager.canIntrospect()` (`frameworks_base/services/accessibility/java/com/android/server/accessibility/AccessibilityManagerService.java:3109-3112`), which is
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
| Key mode | `INJECT_SYNC = false` is passed as `async`, and `async ? ASYNC : WAIT_FOR_FINISH` then picks **WAIT_FOR_FINISH** | `InputShellCommand.java:91`, `:146-150`, `:403` |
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
| Keep grants while clearing | `clearApplicationUserData(pkg, keepState, …)` passes `keepState` down as `keepSystemState`, and PackageManagerService calls `resetRuntimePermissions` only `if (!keepSystemState)`. With `keepState=true` AMS also keeps URI grants and notification state. `pm clear` always passes `false`. The similarly named `clearApplicationUserDataWithoutPermissionReset` only sets `restorePregrantedPermissions=false`: grants are **still reset**. Clearing another package's data needs `CLEAR_APP_USER_DATA`, which the shell package holds | `frameworks_base/core/java/android/app/IActivityManager.aidl:347-349`; `ActivityManagerService.java:4458-4461`, `:4519-4527`, `:4591-4601`; `frameworks_base/services/core/java/com/android/server/pm/PackageManagerService.java:3792-3809`; `frameworks_base/packages/Shell/AndroidManifest.xml:204` |
| `pm grant` | One permission per call, **or `--all-permissions`**, which grants every requested runtime permission of the package in one call (of every package if none is named), skipping failures | `PackageManagerShellCommand.java:2786-2848` |
| `pm install` | Session-based. With `-S <size>` or `-`, the APK streams from stdin straight into the session, with no `/data/local/tmp` copy | `PackageManagerShellCommand.java:168`, `:1693`, `:1856` |
| `settings get/put` | `SettingsService` calls the settings provider's `IContentProvider.call(CALL_METHOD_GET_<NS>, key)`. One key per invocation | `frameworks_base/packages/SettingsProvider/src/com/android/providers/settings/SettingsService.java:260-267`, `:350-369` |
| `settings list <ns>` | Every key of a namespace in one call | `SettingsService.java:325` |

Consequences:
- **#38 `app reset --keep`.** Today that is `pm clear` followed by N `pm grant` calls, each its own process chain. Two shorter
  routes:
  - one binder call: `IActivityManager.clearApplicationUserData(pkg, keepState=true, observer, user)` from a dex helper
    (keeps runtime grants by skipping `resetRuntimePermissions`) [C for the code path; the end state still needs a device
    probe: data gone and grants kept];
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

### 1.7 `dumpsys` and the per-service cost

`dumpsys` (`frameworks_native/cmds/dumpsys/dumpsys.cpp`):
- It lists services through servicemanager (`dumpsys.cpp:317`) and looks each one up (`:431`). The shell may list them
  (`system_sepolicy/private/shell.te:389`) and find most services (`shell.te:394-414`).
- For each service it opens a pipe and starts a thread that runs the binder `dump()` call (`dumpsys.cpp:439-470`). The output
  is then copied with a `poll()` timeout (`:526`).
- The default timeout is **10 s per service** (`:139`); `-t` takes seconds and `-T` milliseconds (`:194`, `:205`).
- The shell package holds `DUMP` (`frameworks_base/packages/Shell/AndroidManifest.xml:175`).

So one `dumpsys X` is one process, 2 binder calls and the service's own work. Per service:

| Service | Where the work happens | Cost driver | Source |
|---|---|---|---|
| `activity` (sub-verbs) | system_server, under the AM lock for most sections | whole-state text, tens of KB | [E] |
| `window` | system_server, under the WM lock | the full `dumpsys window` is ~52 KB per poll [M bytes, beyond-adb.md §3] | beyond-adb.md |
| `gfxinfo <pkg>` | system_server calls **into the app**: `thread.dumpGfxInfo(tp.getWriteFd(), args)` through a `TransferPipe`. A **frozen** (cached) process is skipped with `Skipped: process is frozen` | one IPC into the app per process. Only HWUI's renderer reports, so Flutter, SurfaceView, games and video report nothing useful [E] | `frameworks_base/services/core/java/com/android/server/am/ActivityManagerService.java:2260`, `:13225-13240` |
| `meminfo` | system_server asks each process (or one, with a pid/pkg) | walks every process when no target is given | `ActivityManagerService.java:2258`, `:2434` |
| `battery` | BatteryService state | cheap | `frameworks_base/services/core/java/com/android/server/BatteryService.java:1419-1469` (shell) |
| `thermalservice` | ThermalManagerService prints `Current temperatures from HAL:` and calls the thermal HAL | one HAL call | `frameworks_base/services/core/java/com/android/server/power/thermal/ThermalManagerService.java:1006` |
| `SurfaceFlinger --latency <layer>` | SurfaceFlinger main thread: per-layer timestamps from a ring of `NUM_FRAME_RECORDS = 128` | cheap, and **works for any app type**, because it is per layer and not per renderer | `frameworks_native/services/surfaceflinger/SurfaceFlinger.cpp:7230-7231`; `frameworks_native/services/surfaceflinger/FrameTracker.h:42` |
| `SurfaceFlinger --frametimeline` | the frame timeline (jank classification per frame) | text dump | `SurfaceFlinger.cpp:7226` |
| `SurfaceFlinger` (full) | SurfaceFlinger allows uid shell without `DUMP` | large | `SurfaceFlinger.cpp:7200` |

### 1.8 `getprop` / `setprop` and the property area

- `getprop` (`system_core/toolbox/getprop.cpp`) is a plain native binary. With no arguments it walks
  `__system_property_foreach` + `__system_property_read_callback` (`getprop.cpp:41-43`), and `-T`/`-Z` print each
  property's type or SELinux context (`getprop.cpp:111-128`). It reads the **mmapped property files under
  `/dev/__properties__/`**. Reading a property costs no IPC at all: the whole call is process start-up.
- Who may read: every domain may search `/dev/__properties__` and read `properties_serial` and `property_info`
  (`system_sepolicy/private/domain.te:123-125`). `get_prop` is `{ getattr open read map }` on the context's file
  (`system_sepolicy/public/te_macros:389`). The shell may read `core_property_type` and `exported3_system_prop`
  (`domain.te:512-513`), plus `serialno_prop` (`shell.te:212`) and others. Contexts the shell may not read are skipped
  silently by `foreach`, so "no value" and "not readable" look the same. Feature-detect with `getprop -Z <name>`.
- **Waiting without polling**: bionic exports `__system_property_wait(pi, old_serial, &new_serial, timeout)` (API 26+,
  *(fetched)* `bionic/libc/include/sys/system_properties.h:95-109`). It blocks on the property's serial (a futex) and
  returns when the value changes. A resident agent can therefore implement `wait prop sys.boot_completed=1`, or any `wait
  prop`, with **0 forks and 0 polls**, inside the same process that answers other requests.
- `setprop` sends to init's `property_service` socket (`set_prop` = `unix_socket_connect($1, property, init)`,
  `te_macros:378`). init checks SELinux `property_service:set` (`system_core/init/property_service.cpp:162-175`). The shell
  may set `debug.*` (`shell.te:181`), `log.tag.*` (`shell.te:184`), `persist.traced.enable` (`shell.te:188`), and on
  userdebug/eng builds only, `log.*` and `persist.debug.*` (`shell.te:192`, `:253`). Only init writes property files
  (`domain.te:793`).

### 1.9 `logcat` and logd

The protocol, as a client sees it (system_logging, all [C]):
- **Opening a reader.** liblog opens `logdr` as `SOCK_SEQPACKET` (`system_logging/liblog/logd_reader.cpp:294`). It writes
  **one** command line: `stream` or `dumpAndClose`, then ` lids=<n,…>`, ` tail=<n>`, ` start=<sec.nsec>`,
  ` timeout=<s>`, ` pid=<n>` (`logd_reader.cpp:303-344`). logd reads at most 254 bytes and allows one command per
  connection (`system_logging/logd/LogReader.cpp:114`, `:123`).
- **What logd filters itself.** Only log id mask, pid, start time, tail count and deadline
  (`LogReader.cpp:246`; `system_logging/logd/LogReaderThread.cpp:134-152`). **Tag, priority, regex, `--uid` and `-m`
  are all filtered in the client** (`system_logging/logcat/logcat.cpp:240-243`, `:1206`, `:1173`;
  `system_logging/liblog/logprint.cpp:198-200`). So `logcat -s MyTag:V` still moves every entry of the selected buffers
  out of logd and through the client.
- **Who sees what.** A reader without log credentials sees only entries of its own uid
  (`system_logging/logd/SerializedLogBuffer.cpp:267`). Credentials are uid root/system/log or the `AID_LOG` supplementary
  group (`system_logging/logd/LogPermissions.cpp:47`, `:142`). adbd gives the shell `AID_LOG`
  (`packages_modules_adb/daemon/main.cpp:105`, `:118`). Anything adbd starts, the resident agent included, therefore reads
  every uid's logs. SELinux agrees: `read_logd(shell)` and `control_logd(shell)` (`shell.te:325-326`). The `security`
  buffer is dropped from the mask without an error for anyone but system (`LogReader.cpp:49`, `:191`).
- **Wire format.** One entry per `recv` (`logd_reader.cpp:377-378`). Each entry is a `logger_entry` header (`len`,
  `hdr_size`, `pid`, `tid`, `sec`, `nsec`, `lid`, `uid`; `system_logging/liblog/include/log/log_read.h:40-47`) followed by a
  payload of at most 4068 bytes (`system_logging/liblog/include/log/log.h:71`). A text payload is a priority byte, then
  `tag\0`, then `msg\0` (`system_logging/liblog/README.protocol.md:72`). An event payload is an `int32` tag followed by
  typed elements (`README.protocol.md:34-59`; types at `system_logging/liblog/include/log/log.h:102-106`). `logcat -B` writes these raw entries
  (`logcat.cpp:1212`). This is a stable, compact binary format: the agent can parse it itself and never format text it
  will discard.
- **Option semantics.** `-d` means `dumpAndClose` (`logcat.cpp:760`). `-t N`/`-T N` with an all-digit value is a
  **count** (`tail=`); anything else is a **time** (`start=`) (`logcat.cpp:765-768`, `:1036-1038`). `--pid` takes one pid
  and is pushed to logd (`logcat.cpp:697`). The default buffers are main, system and crash (`logcat.cpp:830`). `-L` reads
  pstore, not logd (`logcat.cpp:756`; `system_logging/liblog/pmsg_reader.cpp:44`). A non-blocking read ends on a 2 s
  socket timeout (`logcat.cpp:1186-1187`). The `--wrap` timeout only applies together with a start time
  (`LogReader.cpp:239`).
- **The control socket `logd`** (mode 0666; `system_logging/logd/logd.rc:2`): `clear`, `getLogSize`,
  `getStatistics`, `setPruneList`. With credentials, the shell clears **all** uids' entries
  (`system_logging/logd/CommandListener.cpp:90`).

What the agent can do with this:
- Open `logdr` once with `stream lids=0,2,3,4 start=<t>`, parse the binary entries, and filter by package uid/pid, tag,
  priority and regex **on the device**.
- Push only matches (NDJSON) or summaries to the host. That covers `logcat --pkg/--until` (#40), `wait log` (#35), crash
  triage, and `watch` log events (#62).
- Because filtering is by **uid** (from the entry header), the stream survives app restarts. Stock's `--pid` loses the app
  as soon as its pid changes.

### 1.10 `run-as`

- **Conditions** (`system_core/run-as/run-as.cpp`): the caller is shell or root (`:211`); run-as is not disabled by
  `ro.boot.disable_runas` (`:217`); the target is an app uid (`:254`); and the app is **debuggable** (`:259`). There is
  no path for `profileable`.
- **What it does:**
  1. keeps the caller's supplementary groups and adds the shared app gid (`:154`, `:162`);
  2. changes uid/gid (`:278-280`);
  3. sets the SELinux context with seinfo `…:fromRunAs` (`:283-284`), which `seapp_contexts` maps to the **`runas_app`**
     domain (`system_sepolicy/private/seapp_contexts:219`);
  4. `chdir`s to `/data/user/<u>/<pkg>` (`:265`, `:289`);
  5. `execvp`s the command (`:306`).
- **Exec from `/data/local/tmp`: no.** `neverallow { domain -shell } shell_data_file:file no_x_file_perms`
  (`system_sepolicy/private/shell.te:692`). runas_app **may read** shell data files (`untrusted_app_all.te:58`) and **may
  execute files in the app's own data dir** (`allow runas_app app_data_file:file execute_no_trans`,
  `system_sepolicy/private/runas_app.te:11`).
  - So the deploy route for an in-sandbox agent is: `run-as <pkg> cp /data/local/tmp/adb2-agent code_cache/` (or `cat |`
    into it), then `run-as <pkg> ./code_cache/adb2-agent`.
  - This is the same pattern Android Studio's inspectors use [E].
- **runas_app powers** (`runas_app.te:14-18`): ptrace the app, read its `/proc` entries, and connect to the app's unix
  sockets. Apps may connect to runas_app's abstract sockets (`untrusted_app_all.te:101-104`).
- **No shell↔runas_app socket rule** was found (runas_app → shell is measured denied, agent-cold-start.md §1). The host must reach an in-sandbox agent through a `run-as` pipe (its
  stdio) or through adbd (`adbd` may connect to app sockets, `system_sepolicy/private/adbd.te:129`; runas_app is an appdomain [E]). In other
  words: `adb forward tcp:X localabstract:adb2.<pkg>` reaches it, but the resident shell agent cannot [E: needs a device
  probe].

### 1.11 `perfetto`, `atrace`, `simpleperf`

- `perfetto` run from the shell transitions to the `perfetto` domain (`shell.te:51`) and talks to `traced` through
  `traced_consumer` (`shell.te:37`). The shell may read and delete the trace files (`shell.te:66`), and it may set
  `persist.traced.enable` (`shell.te:188`).
- `atrace` runs as shell with no domain change (`shell.te:11`) and writes the permitted tracefs nodes (`shell.te:9`).
  The tracefs root is only writable on debug builds (`shell.te:14`). Thermal tracepoints
  (`events/thermal/thermal_temperature`) are labelled `debugfs_tracing` (`system_sepolicy/private/genfs_contexts:317`),
  so a trace can include temperatures even where `/sys/class/thermal` is unreadable.
- `simpleperf` runs as shell (`shell.te:136`), but `perf_event` is allowed only on `self` (`shell.te:154`). Profiling an
  app needs it to be profileable/debuggable [E].
- The perfetto source is not cloned. The data-source names (`android.surfaceflinger.frametimeline`, `linux.process_stats`,
  `android.power`) and their availability per release are [E], to be checked against perfetto docs at implementation
  time (#66).

### 1.12 `getevent` / `sendevent` / `uhid` / `uinput`

| Path | Shell can | Source [C] |
|---|---|---|
| `/dev/input/event*` read (`getevent`) | **yes**: DAC `0660 root input` + `AID_INPUT` from adbd + SELinux `input_device:chr_file r_file_perms`. `getevent` opens it `O_RDONLY` | `system_core/rootdir/ueventd.rc:75`; `packages_modules_adb/daemon/main.cpp:118`; `shell.te:374`; `system_core/toolbox/getevent.c:323` |
| `/dev/input/event*` write (`sendevent`) | **no**: `neverallow shell input_device:chr_file no_w_file_perms` ("b/30861057: Shell access to existing input devices is an abuse") | `shell.te:588-595` |
| `/dev/uhid`, `/dev/uinput` (create a virtual device) | **yes**: both are labelled `uhid_device` (`system_sepolicy/private/file_contexts:257` for uinput), the shell has `rw_file_perms` on it (`shell.te:4`), which includes `ioctl` (`system_sepolicy/public/global_macros:26`); no `allowxperm`/`neverallowxperm` narrows ioctls on `uhid_device` for shell; DAC is `0660 uhid uhid`, and adbd adds `AID_UHID` | `ueventd.rc:70-71`; `packages_modules_adb/daemon/main.cpp:121` |

The platform's own `hid` (`/dev/uhid`) and `uinput` (`/dev/uinput`) commands are `app_process` tools
(`frameworks_base/cmds/hid/hid.sh`; `frameworks_base/cmds/hid/jni/com_android_commands_hid_Device.cpp:50`;
`frameworks_base/cmds/uinput/jni/com_android_commands_uinput_Device.cpp:49`). A **native agent can open `/dev/uinput`
itself** and register a virtual multitouch screen. It then injects touches with microsecond timing, no JVM and no
system_server call, and they arrive through the real input pipeline. That matters for games and for record/replay. Costs
and caveats [E, needs device probe]:
- a new input device appears, which apps can see;
- the touchscreen must be associated with the display (`INPUT_PROP_DIRECT` and axis ranges matching the display size);
- the device is removed when the fd closes.

### 1.13 `app_process` helpers (dex) and hidden APIs

- `app_process` without `--zygote` starts `RuntimeInit` with the given class (`frameworks_base/cmds/app_process/app_main.cpp:271-338`).
  It needs `ANDROID_DATA` for its dalvik-cache (`app_main.cpp:141-146`), which is why `uiautomator.sh` points it at
  `/data/local/tmp`.
- **Hidden APIs are not enforced in an `app_process` runtime.** ART's runtime option `HiddenApiPolicy` defaults to
  `hiddenapi::EnforcementPolicy::kDisabled` *(fetched: `art/runtime/runtime_options.def:144-146`; also the member
  initialiser at `art/runtime/runtime.cc:368`)*. `AndroidRuntime.cpp` passes no hidden-API option (a grep of
  `frameworks_base/core/jni/AndroidRuntime.cpp` for `hidden-api`/`hiddenapi` finds nothing). Enforcement is set per app by
  the zygote at fork, which `app_process --application`/non-zygote starts never go through. So a jar pushed to
  `/data/local/tmp` may call `@hide` APIs by reflection [C]. The resident UiAutomation probe in the screen-ui note is a
  pushed jar that did so on Android 17 (screen-ui.md). Releases before 17 are [E].
- Cost: one JVM start per invocation, unless the helper stays resident. The screen-ui note puts a JVM start in the
  hundreds of ms [see screen-ui.md; PLAN §1: "uiautomator's JVM start + dump ~2.1 s"].

## 2. What the `shell` uid (SELinux domain `shell`) can and cannot do

Four layers decide every "shell can X":
1. SELinux allow rules;
2. neverallows;
3. DAC and groups (adbd's supplementary groups, `packages_modules_adb/daemon/main.cpp:118-123`);
4. kernel checks (ptrace access mode on some `/proc/<pid>` files).

Layer 4 is not in these sources, so rows that depend on it say "needs device probe".

| Resource | Verdict | Layers verified | Source [C] |
|---|---|---|---|
| `/proc/<pid>/` dirs and `stat`, `status`, `cmdline` of apps | **yes** | SELinux: `allow shell domain:dir …` / `domain:{file lnk_file} { open read getattr }`. DAC: `/proc` is mounted `hidepid=2,gid=readproc` and adbd adds `AID_READPROC` | `shell.te:459-460`; `system_core/init/first_stage_init.cpp:367`; `packages_modules_adb/daemon/main.cpp:113`, `:121` |
| `/proc/<pid>/smaps`, `maps`, `io`, `environ` of apps | **probably no** | SELinux allows the read (above) and the app-file neverallow exempts shell (`system_sepolicy/public/te_macros:196`), but the kernel's ptrace-read check needs the same uid or `CAP_SYS_PTRACE`. The shell may only ptrace itself (`shell.te:483`; `te_macros:205`) | needs device probe. Use `dumpsys meminfo <pkg>` (the app reports itself), or `run-as` for debuggable apps |
| `/proc/stat`, `/proc/meminfo`, `/proc/pressure/io` | **yes** | SELinux | `shell.te:428-441`; `genfs_contexts:25`, `:41`, `:37` |
| `/proc/pressure/cpu`, `/proc/pressure/memory` | **no** (no shell rule) | SELinux | `genfs_contexts:36`, `:38` (only `system_sepolicy/private/virtualizationmanager.te:99` is granted) |
| cpufreq `/sys/devices/system/cpu` | **yes** (every domain) | SELinux | `system_sepolicy/private/domain.te:226`; `genfs_contexts:135` |
| battery `sysfs_batteryinfo` (power_supply) | **yes, if the vendor labels it so** | SELinux | `shell.te:487-488`; the label is vendor policy |
| `/sys/class/thermal` (`sysfs_thermal`) | **no** in platform policy (only system_server) | SELinux | `system_sepolicy/public/file.te:163`; `system_sepolicy/private/system_server.te:547`. Use `IThermalService` (the shell holds `DEVICE_POWER`) or `dumpsys thermalservice` |
| GPU frequency (`sysfs_gpu`, `/sys/class/gpu`) | **no** (only `gpu_sphal_domain`) | SELinux | `genfs_contexts:139`; `system_sepolicy/private/gpu_sphal_domain.te:5`. Vendor paths (kgsl, mali) are vendor-labelled |
| System properties | core + exported3 + several named contexts; set `debug.*`, `log.tag.*` | SELinux | §1.8 |
| `/dev/input/*` | read yes, write **no** | SELinux, DAC, groups | §1.12 |
| `/dev/uinput`, `/dev/uhid` | rw **yes** | SELinux, DAC, groups | §1.12 |
| logd `logdr`/`logd` | all uids, control too | SELinux, DAC, logd credentials | §1.9 |
| `/data/tombstones`, `/data/anr` | read **yes** | SELinux | `shell.te:21-22`, `:336-337`; `file_contexts:692`, `:673` |
| `/data/system/dropbox` | **no** direct access (only init, system_server and dumpstate) | SELinux | `domain.te:1771`. Use `dumpsys dropbox -p` (needs DUMP + usage stats; the shell holds `DUMP` and `PACKAGE_USAGE_STATS`) |
| `debuggerd -b <pid>` | **no** ("root is required") | code | `system_core/debuggerd/debuggerd.cpp:66-67`. For Java stacks of a live app, `run-as <pkg> kill -3 <pid>` on debuggable apps [E]; ANR traces arrive in `/data/anr` anyway |
| Binder: list and find services | yes, except a list of excluded ones | SELinux + servicemanager | `shell.te:389-414`; `frameworks_native/cmds/servicemanager/ServiceManager.cpp:598` |
| SurfaceFlinger capture by display id | yes (uid check) | code | `SurfaceFlinger.cpp:11039` |
| Framework permissions held by the Shell package | `DUMP`, `INJECT_EVENTS`, `READ_FRAME_BUFFER`, `READ_LOGS`, `PACKAGE_USAGE_STATS`, `SET_ACTIVITY_WATCHER`, `CLEAR_APP_USER_DATA`, `FORCE_STOP_PACKAGES`, `GRANT_RUNTIME_PERMISSIONS`, `MANAGE_APP_OPS_MODES`, `WRITE_SECURE_SETTINGS`, `SET_ANIMATION_SCALE`, `DEVICE_POWER`, `INTERACT_ACROSS_USERS_FULL`, `MANAGE_ACCESSIBILITY`, `INSTALL_PACKAGES`, … | manifest | `frameworks_base/packages/Shell/AndroidManifest.xml:75-583` |
| Abstract unix sockets shell↔shell | yes | SELinux (`allow domain self:unix_stream_socket … connectto`); shell is `mlstrustedsubject` | `domain.te:30`; `system_sepolicy/private/mls:37-38`; `shell.te:1` |
| App (`untrusted_app`) → shell abstract socket | **no**: no allow rule (default deny), and **measured denied** from `untrusted_app` and `runas_app` (`avc: denied { connectto } … tcontext=u:r:shell:s0`) [M, `docs/research/agent-cold-start.md` §1 "Who can connect"] | SELinux | searched for and not found. So an app cannot talk to the resident agent: good for #59's security, bad for in-app SDK ideas |
| Execute from `/data/local/tmp` | shell only | SELinux | `shell.te:692` |

## 3. The fastest correct mechanism per helper (no root)

Four device-side building blocks recur. They map onto the planned components as follows.

| Block | Runs as | What it gives | Ticket |
|---|---|---|---|
| **A. Resident native agent** (Rust, `adb2-agent`, started by adbd) | shell domain, with adbd's groups (LOG, INPUT, READPROC, UHID, READTRACEFS) | logd reader, property read and wait, `/proc` scan, `/dev/uinput` injection, file ops, running `cmd` children | #56/#59 |
| **B. Resident dex helper** (`app_process`, pushed jar) | shell uid | framework binder APIs: UiAutomation (tree mode and act mode), `IProcessObserver`, `IThermalService`, AMS/PM calls, clipboard | screen-ui note, PLAN Phase 4 |
| **C. `abb_exec` / `cmd`** | system_server binder thread | any `cmd <svc>` verb without sh/cmd forks | #57 |
| **D. In-sandbox agent** via `run-as` (debuggable apps only) | `runas_app` domain, app uid | app data (SQLite, prefs, DataStore), the app's `/proc` incl. smaps, the app's sockets | #41 (seed), #78 |

| Helper | Fastest correct mechanism | Why (source) | All app types? | Caveats |
|---|---|---|---|---|
| `wait boot` / `wait prop` (#35) | A: `__system_property_wait` on `sys.boot_completed` (or any readable prop) | §1.8 *(fetched bionic header)* | n/a | API ≥ 26; only readable contexts (`getprop -Z` to check) |
| `wait log <RE>` / `--until` (#35, #40) | A: one `logdr` `stream` with `start=<t>`, binary parse, regex on device | logd filters only lids/pid/time (§1.9) | yes (all apps log through logd); Flutter `print` → tag `flutter` [E] | buffer overrun when a chatty app floods; report `dropped` (logd prunes) [E] |
| `wait gone <pkg>` / process events (#35, #62) | B: `IProcessObserver.onProcessDied` (push), else A: logd events `am_proc_died` (30011) / `am_kill` (30023) | `frameworks_base/core/java/android/app/IProcessObserver.aidl:30-34`; `ActivityManagerService.java:9132`; shell holds `SET_ACTIVITY_WATCHER` (`Shell/AndroidManifest.xml:190`); `frameworks_base/services/core/java/com/android/server/am/EventLogTags.logtags:22`, `:34` | yes | events-buffer route needs no dex helper and works today |
| `wait activity <A>` (#35, #62) | A: logd events `wm_set_resumed_activity` (30043) / `wm_activity_launch_time` (30009) | `frameworks_base/services/core/java/com/android/server/wm/EventLogTags.logtags:24`, `:40` | yes (activity-level; Flutter/RN/games are one activity) | in-app navigation (Compose nav, Flutter routes) is invisible here → use `wait ui` |
| `wait cool` (#35, #39) | B: `IThermalService.getCurrentTemperatures()` every N ms in the helper (binder call, no fork); else A: `cmd thermalservice`/`dumpsys thermalservice` once per poll inside the agent; battery temp from `sysfs_batteryinfo` where labelled | `ThermalManagerService.java:617-619` (needs `DEVICE_POWER`, held: `Shell/AndroidManifest.xml:215`); `/sys/class/thermal` is not shell-readable in platform policy (§2) | n/a | `registerThermalEventListener` (`ThermalManagerService.java:564`) only fires on throttling-status changes, not every degree [E] → poll, but in-process |
| `wait ui --stable` (#35, #37) | B tree mode: own event clock + tree-hash stability; never `waitForIdle(1000,…)` | §1.2 | Views, Compose (with `testTagsAsResourceId` for ids [E]), Flutter only with semantics on [E]; games/SurfaceView: no tree → fall back to `shot` diff | attaching turns a11y on for all apps (§1.2) |
| `shot` (#36) | SurfaceFlinger capture (raw) streamed by `exec-out screencap` or in B (`UiAutomation.takeScreenshot`), encode on host or lz4 | §1.1; screen-ui.md | **yes** — composited pixels include SurfaceView/GL/Flutter | `FLAG_SECURE` → black by design; pass `-d` on multi-display |
| `ui dump/find/tap` (#37) | B tree mode, resident; tap by `ACTION_CLICK` on the node **or** by coordinates through B act mode / `abb_exec input tap` | §1.2, §1.3 | as `wait ui` | single UiAutomation slot: yield to `am instrument` |
| `ui type` / `input text` (#37, #42) | B: `ACTION_SET_TEXT` on focused node; fallback clipboard + `KEYCODE_PASTE`; ASCII-only fast path `abb_exec input text` | §1.3 (`KeyCharacterMap` returns null for unmappable chars) | Views/Compose yes; Flutter if semantics on; games: clipboard/IME only [E] | verify by reading back node text |
| gestures, record/replay (later, M8) | A: `/dev/uinput` virtual touchscreen (no JVM, exact timing, multi-touch); B act mode `injectInputEvent` as fallback; recording from `getevent` (`/dev/input` read allowed) | §1.12 | **yes**, incl. games (real input path) | new input device visible to apps; display association; needs device probe |
| `app run --ready` (#38) | C/B: `am start -W` without `-S` + second readiness signal (log marker via A, `Fully drawn`, or UI text) | §1.4 | yes | `TotalTime` = first frame, not content |
| `app stop` (#38) | C: `abb_exec activity force-stop` (or B `forceStopPackage`) — no 250 ms sleep | §1.4 | yes | — |
| `app reset --keep` (#38) | B: `clearApplicationUserData(pkg, keepState=true)` (1 binder call; not `…WithoutPermissionReset`, which still resets); stock-tools route: `pm clear` + `pm grant --all-permissions <pkg>` (2 calls) | §1.5 | yes | `--all-permissions` grants *all requested*, not "previous" → snapshot via `dumpsys package` first for exact restore |
| `info` / `checkpoint` / `restore` (#34, #63) | A: props from the property area (0 IPC); C: `settings list system\|secure\|global` (3 calls) + `appops`/`dumpsys package` per target pkg; restore = `settings put` batch + verify read-back | §1.5, §1.8 | n/a | `security` buffer, dropbox and some props unreadable by design |
| `logcat --pkg` (#40) | A: logd reader, filter by **uid** of the package (stable across restarts) + tag/prio/regex on device | §1.9 | yes | logd keeps a bounded ring; "since launch" = `start=` at launch time |
| crash triage (#40, #62) | A: `lids=4` (crash) stream: Java `FATAL EXCEPTION` (`frameworks_base/core/java/com/android/internal/os/RuntimeInit.java:80-93`, tag `AndroidRuntime`), native `Fatal signal` + `*** *** ***` dump (`system_core/debuggerd/handler/debuggerd_handler.cpp:329-330`; `system_core/debuggerd/libdebuggerd/utility.cpp:94`; `system_core/debuggerd/libdebuggerd/tombstone.cpp:188`); ANR: `ANR in <proc>` (`frameworks_base/services/core/java/com/android/server/am/ProcessErrorStateRecord.java:550`) + events `am_anr` (30008) + read `/data/anr/*` (shell-readable); tombstone protos `/data/tombstones/tombstone_NN.pb` (shell-readable, `system_core/debuggerd/tombstoned/tombstoned.cpp:122-193`) | §1.9, §2 | Java/Kotlin yes; native yes; Flutter Dart errors are *not* crashes (logged as `E/flutter`) [E]; RN JS fatal → Java exception [E] | `debuggerd -b` needs root; dropbox only via `dumpsys dropbox -p` |
| `watch` (#62) | A: one `logdr` stream of `events`+`crash`(+main filter) parsed as binary events — no text parsing; B adds `IProcessObserver` for foreground/death pushes | §1.9, event tags above | yes | do **not** use `IActivityController` (`am monitor`'s single slot, `ActivityTaskManagerService.java:2795-2800`) |
| screen diff (part of #37 `observe`) | B tree mode keeps the last tree and the event stream; `TYPE_WINDOW_CONTENT_CHANGED` events name the changed subtree, so the diff is computed on the device and only changed nodes go to the host. For games and other tree-less content: A compares raw frames on the device and returns changed rects | §1.1, §1.2 | tree diff: Views, Compose, Flutter with semantics; pixel diff: all | same attach caveat as `ui` |
| telemetry stream (part of #66, `watch`) | A, one process: `/proc/<pid>/stat` (CPU ticks), `/proc/<pid>/status` (VmRSS [E: kernel]), `/proc/stat`, `/proc/meminfo`, `/proc/pressure/io`, cpufreq; battery from `sysfs_batteryinfo` where labelled; temperatures from B (`IThermalService`). NDJSON at N Hz | §2 | n/a (per process) | no PSI cpu/mem, no GPU freq, no `smaps` for shell (§2) |
| `trial` / `fresh-start` (#39) | composition, all on the device in one host round trip: `force-stop` (C, no `-S` sleep) → `clearApplicationUserData(keepState=true)` or `pm clear` + `pm grant --all-permissions` → `am start -W` → logd marker wait (A) → `wait cool` (B). Detach UiAutomation first | §1.2, §1.4, §1.5, §1.9 | yes | the 250 ms `-S` sleep and the a11y side effect are the two traps |
| `prep` (#63) | C: `settings put global {window,transition,animator}_animation_scale 0` (shell holds `SET_ANIMATION_SCALE`, `WRITE_SECURE_SETTINGS`: `Shell/AndroidManifest.xml:157`, `:160`), stay-awake and demo mode through their `cmd`/`settings` verbs [E: exact keys per release]; snapshot with `settings list` first | §1.5 | yes | restore = batch `settings put` + read-back verify |
| dialog dismiss (#42) | B tree mode over **all windows** (the `--windows` path: `getWindowsOnAllDisplays`) to find system dialogs (ANR "Close app", permission prompts) and `ACTION_CLICK` the button | `DumpCommand.java:92-98` | yes (system dialogs are Views) | ANR dialogs can be disabled by settings; detect via `am_anr` too |
| deeplink (#42) | C: `am start -W -a android.intent.action.VIEW -d <uri> [<pkg>]`; read `Status`/`Activity` and treat `START_DELIVERED_TO_TOP` (no wait, `TotalTime 0`) as "delivered to running app" | §1.4 | yes | Flutter/RN routes are inside one activity → confirm with `wait ui` or a log marker |
| `perf` (#66) | per-frame for **all** app types: SurfaceFlinger per-layer data (`--latency` ring of 128 frames, or perfetto FrameTimeline); HWUI detail: `gfxinfo framestats`; CPU: `/proc/<pid>/stat` from A (readable); memory: `dumpsys meminfo <pkg>` (smaps not shell-readable); Flutter: Dart VM service only for debug/profile builds | §1.7, §1.11, §2 | yes via SurfaceFlinger; gfxinfo is HWUI-only | `gfxinfo` skips frozen processes; detach UiAutomation during perf (§1.2) |
| `lease` (#64) | A: bind an abstract socket `@adb2-lease`; held while the holder's connection lives | `domain.te:30` (self connectto); apps cannot connect to shell sockets (§2) | n/a | per beyond-adb.md §3.8 |
| `sync` / `seed` into app sandbox (#41) | D: `run-as <pkg>` + tar stream on stdin; for agent-side work copy the agent into `code_cache/` (exec from `/data/local/tmp` is forbidden for runas_app) | §1.10 | debuggable builds only | `ro.boot.disable_runas`; no profileable path |
| data inspection (Room/SQLite, SharedPreferences, DataStore) (#78) | D: in-sandbox agent (copied to `code_cache/`) opens `databases/*.db` read-only with SQLite locking (same uid as the app), reads `shared_prefs/*.xml` and `files/datastore/*.preferences_pb` | §1.10 | debuggable apps of any framework (Flutter `sqflite`/`shared_preferences` use the same files [E]) | the app caches prefs in memory: writes from outside are not seen until restart [E]; never write while the app runs |

### API-level caveats (Android 10 → 17)

Only the android-17.0.0_r2 tag was read. The rows below are [E] unless they carry a source. Each one is a
feature-detection rule for the helper, not an assumption.

| Mechanism | Caveat | Detect by |
|---|---|---|
| `__system_property_wait` | API 26+ *(fetched header)*, so present on all targets | n/a |
| `screencap -j` | only from 16.0.0_r1 (screen-ui.md) | `screencap -h` text or try and check the exit code |
| `pm grant --all-permissions` | present at 17; not checked earlier [E] | try it; fall back to per-permission calls |
| `clearApplicationUserData(keepState)` | the `keepState` parameter is old (backup/restore uses it) [E]; behaviour per release [E] | device probe: grants survive |
| `UiAutomation.FLAG_DONT_USE_ACCESSIBILITY` | present at 17; earlier [E] | reflection field lookup |
| Protobuf tombstones (`.pb`) | `tombstoned` writes both at 17 (`tombstoned.cpp:189-193`); older releases have text only [E] | list `/data/tombstones` |
| `/dev/input` write ban for shell | neverallow references b/30861057 (≈ Android 8) [E] | n/a: always use uinput |
| `run-as` → `runas_app` domain | present at 17; older releases ran as the app's domain [E] | `run-as <pkg> id -Z` |
| logd binary protocol | `logger_entry` v4 layout at 17; stable for years [E] | `hdr_size` field is in every entry: parse by it |
| SurfaceFlinger FrameTimeline | `--frametimeline` at 17; perfetto data source availability per release [E] | `dumpsys SurfaceFlinger --frametimeline` non-empty |

## 4. Ranked mechanisms to adopt

Rank = (agent calls it saves × how often agents need it) ÷ build risk. Each row gives the ticket that carries it.

| # | Mechanism | Wins | Ticket(s) | Build risk |
|---|---|---|---|---|
| 1 | **On-device logd reader** (binary `logdr` stream, uid/tag/regex filter on device) | every `wait log`, `logcat --pkg`, crash/ANR triage and `watch` without polling or text grep; survives app restarts (uid filter) | #76 (new), #40, #35, #62 (comment) | low: protocol is one command line + a fixed header (§1.9) |
| 2 | **Resident UiAutomation with own stability rule, two modes** (tree / act-only `FLAG_DONT_USE_ACCESSIBILITY`), yields to `am instrument` | removes the JVM start and the 1 s `waitForIdle` floor per dump; works on never-idle apps; act mode does not switch a11y on | #37, #35 (comment); PLAN M4 | medium: hidden-API reflection, single-slot handling |
| 3 | **Property read + `__system_property_wait`** inside the agent | `wait boot`/`wait prop` and `info` props with 0 forks | #35, #34 (comment) | low |
| 4 | **Framework calls through `abb_exec`/`cmd` instead of wrappers, and the right verbs** (`am start -W` without `-S`, `pm grant --all-permissions`, `settings list`) | drops sh+sh+cmd per call; drops the 250 ms sleep; N grants → 1 | #57, #38, #34, #63 (comment) | low |
| 5 | **Dex-helper binder APIs**: `clearApplicationUserData(keepState=true)`, `IProcessObserver`, `IThermalService.getCurrentTemperatures` | `app reset --keep` in 1 call; pushed process events; `wait cool` without a process per poll | #38, #62, #35 (comment) | medium: hidden/system APIs, per-release |
| 6 | **Screencap fixes**: stdout only (no media-scanner fork), always `-d`, raw + host encode, classify black frames (`FLAG_SECURE` / off / not drawn) | avoids the quality-100 encoder and a second process chain | #36 (comment) | low |
| 7 | **SurfaceFlinger per-layer frame data** (`--latency`, `--frametimeline`, perfetto FrameTimeline) as the all-app-types frame source, `gfxinfo` only as HWUI detail | jank for Flutter/SurfaceView/games, which gfxinfo cannot see | #66 (comment) | medium |
| 8 | **Unicode-safe text input** (`ACTION_SET_TEXT`, clipboard paste fallback, read-back verify) | `input text` cannot type non-ASCII at all (§1.3) | #42, #37 (comment) | low-medium |
| 9 | **`/dev/uinput` virtual touchscreen from the native agent** | exact-timing multi-touch for games and replay, no JVM, no system_server | #77 (record/replay, M8 builds on it) | medium: needs device probe for display association |
| 10 | **In-sandbox agent via `run-as` (copied to `code_cache/`)** for data inspection and seeding | Room/SQLite, SharedPreferences, DataStore inspection without Android Studio; per-app smaps | #78, #41 (comment) | medium: debuggable apps only |

Not adopted, with the reason:
- `IActivityController` for crash/ANR: a single system-wide slot shared with `am monitor` and monkey
  (`frameworks_base/services/core/java/com/android/server/wm/ActivityTaskManagerService.java:2795-2800`). It would break other tools.
- `sendevent`: writes to `/dev/input` are neverallowed for shell (§1.12).
- `debuggerd -b` for ANR-style native stacks: root only (§2).
- Reading `/proc/<pid>/smaps` of apps from the shell agent: the kernel's ptrace-read check is expected to deny it. Use
  `dumpsys meminfo` or `run-as` (needs device probe).
- Raw Rust binder calls into Java services: transaction codes change per release (§1.6). The dex helper owns framework calls.

## Needs a device probe (open)

1. `/proc/<pid>/smaps|io` of an app from the shell agent (kernel ptrace mode).
2. `FLAG_DONT_USE_ACCESSIBILITY`: confirm accessibility stays off for apps (`AccessibilityManager.isEnabled()` in a test app).
3. `/dev/uinput` touchscreen: display association and injection latency on the emulator and on a USB phone.
4. `input text` with non-ASCII: the exact failure output (NPE text and exit code).
5. Whether vendor policy makes `/sys/class/thermal` or `power_supply` readable on the test phone.
6. `adb forward … localabstract:` reaching a `runas_app` abstract socket.
7. The perfetto data sources available on the emulator image and the USB phone.

