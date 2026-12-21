---
name: device-lab
description: Getting and releasing an Android device or emulator safely for tests and benchmarks. Use before any command that needs a device, and when cleaning up after device work.
---

The adb server on port 5037 and the AVDs are shared with other sessions and tools on this machine. Isolation is the leading word: every experiment runs on its own server port and its own emulator instance.

## Steps

0. **Pick a scratch dir** for logs and PIDs: `SCRATCH=${SCRATCH:-$(mktemp -d)}`. Use a private subdir of your session scratchpad (e.g. `scratchpad/<ticket>/`): parallel agents share the scratchpad and have overwritten each other's PID files. PIDs written here are the only processes you may stop.
1. **Pick a private server port** in 5130–5199, and export `ANDROID_ADB_SERVER_PORT=<port>` in every command. Stock adb and adb2 both honour it. Also `unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL` first: `ADB_SERVER_SOCKET` overrides the port (`client/commandline.cpp`), and an inherited serial silently changes what a test checks.
   - **Start your server without USB unless you need the phone:** `ADB_USB=0 adb start-server`. Every server otherwise opens USB and can grab the shared phone from the server that holds it (`client/main.cpp` calls `usb_init()` unless `ADB_USB=0`; `ADB_LIBUSB` only picks the backend). Only one server can hold a USB device at a time.
   - For a server that must see no devices at all, add `ADB_LOCAL_TRANSPORT_MAX_PORT=5554` (disables the emulator port scan, `transport_emulator.cpp`).
   - Every server scans emulator ports 5555–5585 and attaches to other sessions' emulators too: always pass `-s <your serial>`.
2. **Check for an existing device.** Run `adb devices -l` on your port. A physical phone the user plugged in is fine to use read-mostly; ask before installing or wiping anything on it.
3. **Otherwise start your own emulator**, read-only, on an even console port in **5560–5584**. adb servers only auto-scan emulator adb ports 5555–5585 (`client/transport_emulator.cpp:51` at android-17.0.0_r2), so an emulator on console 5586 or higher is invisible to a freshly started server unless registered by hand. Give each parallel agent its own console port (team workers: use your slice in `docs/agents/team.md`, Per-assignment facts):
   ```
   ANDROID_ADB_SERVER_PORT=<your port> ADB_USB=0 ADB_MDNS=0 \
   ~/Library/Android/sdk/emulator/emulator -avd Pixel_10_b -no-window -no-audio -no-boot-anim \
     -read-only -no-snapshot-save -port 5570 -gpu swiftshader_indirect > "$SCRATCH/emu.log" 2>&1 &
   echo $! > "$SCRATCH/emu.pid"
   ```
   **Set `ANDROID_ADB_SERVER_PORT` and `ADB_USB=0` on the emulator command itself.** The emulator registers with an adb server at boot and, with the variable unset, starts one on 5037 that inherits its environment: without `ADB_USB=0` that server grabs the user's USB phone from the server holding it. Observed four times on 2026-12-20; the stray server's environment carried `ANDROID_EMULATOR_WRAPPER_PID`, and the emulator binary reads `ANDROID_ADB_SERVER_PORT` (`strings qemu-system-aarch64`).
   `-read-only` lets several instances share one AVD. Record the PID, because it is the only emulator you may stop.
4. **Wait for boot.** Done when `adb -s emulator-5570 shell getprop sys.boot_completed` prints `1`. This takes about 60–120 s cold.
5. **Clean up when done.** Kill only your recorded PID (`kill $(cat "$SCRATCH/emu.pid")`) and kill only your private server (`adb -P <port> kill-server`). Remove what you created under `/data/local/tmp`.

## Optional target: 16 KB page-size AVD (`adb2-16k`)

For anything that ships a native binary to the device (the agent, #104): a 4 KB-aligned ELF segfaults (rc 139) at start on a 16 KB kernel. Image `system-images;android-35;google_apis_ps16k;arm64-v8a`, private AVD, never modify the shared ones:
```
sdkmanager "system-images;android-35;google_apis_ps16k;arm64-v8a"   # a ~1-2 GB download (on 2026-12-21 this Mac had an empty image dir)
echo no | avdmanager create avd -n adb2-16k -k "system-images;android-35;google_apis_ps16k;arm64-v8a" -d pixel_6
```
Boot it as in step 3 (`-avd adb2-16k`, own console port, `-read-only`) only when `sysctl -n vm.loadavg` load1 < 5 and at most one other qemu runs. Confirm `adb -s emulator-<port> shell getconf PAGE_SIZE` prints 16384. Check a binary before pushing it: `tools/check-agent-align.sh <elf>` (every PT_LOAD p_align must be >= 0x4000).

## Gotchas
- `adb kill-server` without `-P`/env, or `adb start-server` on 5037, disrupts other sessions. Always pass your port.
- zsh does not word-split `$A` when `A="adb -s X"`. Use bash for scripts with command variables.
- `screencap`/`exec-out` output is binary: redirect to a file, never into the terminal.
- Emulator numbers are not USB numbers. Benchmarks must name the transport (`adb-bench`).
