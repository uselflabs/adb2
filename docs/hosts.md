# Hosts: macOS, Linux (incl. WSL2), Windows

CI (`.github/workflows/ci.yml`) runs `cargo fmt --check`, `cargo clippy ... -D warnings` and
`cargo nextest run --workspace` on `ubuntu-latest`, `macos-latest` and `windows-latest`.
The device-side `adb2-agent` is built for Android in its own job.

## Passthrough per host

Every command that adb2 does not implement natively runs stock adb (ADR-0002 §2, ADR-0003).
Lookup and the recursion guard are the same everywhere: `$ADB2_STOCK_ADB` (empty = unset), else the
first `adb` on PATH that is not adb2 itself; `ADB2_PASSTHROUGH_DEPTH` stops at 5 hops.

| | Unix (macOS, Linux, WSL2) | Windows |
|---|---|---|
| Launch | `exec` (adb2 is replaced) | spawn, inherit stdio, wait, exit with the child's full 32-bit exit code |
| Executable test | `access(X_OK)` on a regular file | regular file whose extension is in `%PATHEXT%` (default `.COM;.EXE;.BAT;.CMD`) |
| "Is it me" | same device + inode (symlinks, hardlinks) | same canonical path, case-folded (hardlinks not detected; the depth counter still stops a loop) |
| Empty PATH entry | cwd (POSIX) | skipped |
| Ctrl-C / Ctrl-Break | delivered to stock, adb2 is gone after `exec` | adb2 swallows them while waiting (console control handler, not the inherited "ignore" flag) so only stock reacts |

Known differences from running stock adb directly on Windows:

- Arguments are re-quoted by Rust's `std::process::Command` (CommandLineToArgvW rules). The child
  sees the same argv strings, but its command line is equivalent rather than byte-identical to what
  adb2 received.
- A `.cmd`/`.bat` stock adb runs through `cmd.exe`; Rust refuses arguments it cannot quote safely
  for it, and adb2 then prints one error line. The real stock adb is an `.exe`.
- Spawn plus wait costs more than `exec` [E, not measured]; no speed claim is made for Windows.

## WSL2

The common setup is the Linux build of adb2 inside WSL2, with emulators and a USB phone on the
Windows side, served by a Windows-side adb server:

1. Run the adb server on Windows, listening where WSL2 can reach it (stock adb:
   `adb -a nodaemon server start`, or `adb -a start-server`; `-a` listens on all interfaces, so
   restrict it with the Windows firewall to the WSL2 virtual network).
2. In WSL2, point clients at it with `ADB_SERVER_SOCKET=tcp:<windows-host>:5037`. The host is the
   Windows address as seen from WSL2 (with mirrored networking `127.0.0.1`; otherwise the default
   gateway, `ip route show default`, or the `<hostname>.local` name).
3. Run `adb2` as usual. Today every command is passthrough, so stock adb inherits the environment
   and honours `ADB_SERVER_SOCKET` itself. Honouring it natively in adb2 is ticket #7.

Emulators started by Windows-side `emulator.exe` register with the Windows server, so `adb2 devices`
in WSL2 lists them. The device list can change across the WSL2/Windows boundary (server restarts on
either side, sleep/resume), so agents should re-list devices rather than cache serials.
