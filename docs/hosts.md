# Hosts: macOS, Linux (incl. WSL2), Windows

CI (`.github/workflows/ci.yml`) runs `cargo fmt --check`, `cargo clippy ... -D warnings` and
`cargo nextest run --workspace` on `ubuntu-latest`, `macos-latest` and `windows-latest`.
The device-side `adb2-agent` is built for Android in its own job.

## Passthrough per host

Every command that adb2 does not implement natively runs stock adb (ADR-0002 §2, ADR-0003).
Lookup and the recursion guard are the same everywhere: `$ADB2_STOCK_ADB` (empty = unset), else the
first `adb` on PATH that is not adb2 itself, else the SDK's `platform-tools/adb` (`$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, then `~/Library/Android/sdk` on macOS, `~/Android/Sdk` on Linux, `%LOCALAPPDATA%\Android\Sdk` on Windows; adb2 itself is skipped; the not-found error lists every path tried); `ADB2_PASSTHROUGH_DEPTH` stops at 5 hops.

| | Unix (macOS, Linux, WSL2) | Windows |
|---|---|---|
| Launch | `exec` (adb2 is replaced) | spawn, inherit stdio, wait, exit with the child's full 32-bit exit code |
| Executable test | `access(X_OK)` on a regular file | regular file with extension `.exe .com .bat .cmd` that is also in `%PATHEXT%` (CreateProcess cannot start `.vbs`, `.js`, ...) |
| "Is it me" | same device + inode (symlinks, hardlinks) | same volume serial + file index (case, `.\`, 8.3 names, symlinks, hardlinks) |
| Empty PATH entry | cwd (POSIX) | skipped |
| Killing adb2 | stock is adb2 (exec), nothing to orphan | stock runs in a kill-on-close Job Object with silent breakaway: killing adb2 ends stock, so the caller's pipes close; stock's own detached children (the adb server) are outside the job and survive |
| Ctrl-C / Ctrl-Break | delivered to stock, adb2 is gone after `exec` | adb2 swallows them while waiting (console control handler, not the inherited "ignore" flag) so only stock reacts |

Known differences from running stock adb directly on Windows:

- Killing adb2 ends stock only if stock is an `.exe` (the real one is). A `.cmd`/`.bat` wrapper
  leaves only `cmd.exe` in the job; the `adb.exe` it starts breaks away and is not killed.
- adb2 searches PATH only, never the cwd first (unlike `cmd` and `where`).
- Arguments are re-quoted by Rust's `std::process::Command` (CommandLineToArgvW rules). The child
  sees the same argv strings, but its command line is equivalent rather than byte-identical to what
  adb2 received.
- A `.cmd`/`.bat` stock adb runs through `cmd.exe`; Rust refuses arguments it cannot quote safely
  for it, and adb2 then prints one error line. The real stock adb is an `.exe`.
- Spawn plus wait costs more than `exec` [E, not measured]; no speed claim is made for Windows.

## WSL2

The topology this targets: the adb server runs on **Windows**, and the Linux adb2 inside WSL2 is
only a client of it, via `ADB_SERVER_SOCKET`.

1. On Windows, start the server in the foreground, listening on all interfaces so WSL2 can reach it:
   `adb -a nodaemon server`. Restrict it with the Windows firewall to the WSL2 virtual network.
   With WSL2 mirrored networking, `127.0.0.1` already works and `-a` is not needed.
2. In WSL2, point clients at it with `ADB_SERVER_SOCKET=tcp:<windows-host>:5037`. The host is the
   Windows address as seen from WSL2 (mirrored networking: `127.0.0.1`; otherwise the default
   gateway, `ip route show default`).
3. Run `adb2` as usual. Today every command is passthrough, so stock adb inherits the environment
   and honours `ADB_SERVER_SOCKET` itself. Honouring it natively in adb2 is ticket #7.

**Use the same platform-tools version on both sides.** The client runs
`__adb_check_server_version` (client/adb_client.cpp:251-337): it compares its `ADB_SERVER_VERSION`
(adb.h:72, 41) with the server's. On a mismatch it kills the server (lines 330-333) and tries to
restart it, but a remote server (`ADB_SERVER_SOCKET` to another host) cannot be restarted from the
client (lines 255-258). So a WSL2 client with a different version takes the Windows server down and
every later call fails until someone restarts it on Windows.

Emulators started by Windows-side `emulator.exe` register with the Windows server, so `adb2 devices`
in WSL2 lists them. The device list can change across the WSL2/Windows boundary (server restarts on
either side, sleep/resume), so agents should re-list devices rather than cache serials.
