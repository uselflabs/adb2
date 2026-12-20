# ADB protocol & ecosystem notes (researched 2026-12-20, re-verified 2026-12-21) — all [C]

Everything here is [C] (cited from source and not yet reproduced by our tests) unless it is marked [M].

**Source revision.** AOSP `packages/modules/adb` at the pinned tag `android-17.0.0_r2`: tag object `8d973fd`
(`tools/upstream/PINNED`, ADR-0002), commit `9a91d7d1e4a7`.

- Paths are relative to that repo; line numbers are at that tag.
- The deep internals map, with every round trip and blocking point, is `docs/research/aosp-adb-internals.md`.
- Before 2026-12-21 this note was based on `main` @ `1cf2f017` (2025-03-25). Corrections made on 2026-12-21 are listed in `aosp-adb-internals.md` §7.1.

Source of truth: AOSP `packages/modules/adb` at the tag above.

- B = https://android.googlesource.com/platform/packages/modules/adb/+/refs/tags/android-17.0.0_r2
- The old OVERVIEW.TXT, SERVICES.TXT, SYNC.TXT and protocol.txt now live at `docs/dev/{overview,services,sync,protocol}.md`.
- Wire-format truth is in `adb.h`, `types.h`, `file_sync_protocol.h` and `shell_protocol.h`. Prefer those headers over the docs, which are partly stale (`aosp-adb-internals.md` §7.2).
  - Example: `docs/dev/protocol.md:65` still says version 0x01000000 and maxdata 256 KiB. `adb.h:34-59` says A_VERSION 0x01000001 and MAX_PAYLOAD 1 MiB.

## Client ↔ server (smart socket, localhost:5037 by default)
- **Request.** 4-hex ASCII length + payload, e.g. `000Chost:version`. The length must be 1..MAX_PAYLOAD (`sockets.cpp:826-835`).
- **Reply.** `OKAY`, or `FAIL` + 4-hex length + message (`client/adb_client.cpp:134-153`).
- **Every request uses a new TCP connection** (`client/adb_client.cpp:165`).
- **`host:version`.**
  - Reply: OKAY + `0004` + `0029` (ADB_SERVER_VERSION 41, `adb.h:72`, `adb.cpp:1497-1499`).
  - The stock client then waits for the server to close the socket (`client/adb_client.cpp:286-298`).
  - It is checked once per process, before the first request (`client/adb_client.cpp:340-366`).
  - On mismatch the client prints `adb server version (%d) doesn't match this client (%d); killing...` and restarts the server (`client/adb_client.cpp:330-333`).
- **`host:tport:serial:<s>`** (or `usb|local|any`).
  - Reply: OKAY + 8 raw bytes, the LE TransportId. The socket then becomes a pipe to the next request (`adb.cpp:1342-1359`).
  - Legacy forms: `host:transport:<s>`, and `host:transport-id:<id>`, which returns no id (`client/adb_client.cpp:78-131`).
- **For a device service, the server answers OKAY/FAIL only after adbd has answered the A_OPEN** (`sockets.cpp:620-637,879-973`).
- **Per-device host queries.** `host-serial:<s>:<req>`, `host-transport-id:<n>:<req>`, `host-usb:`, `host-local:` (`sockets.cpp:853-877`).
  - `features`, `get-state`, `get-serialno` and `get-devpath` are answered from server memory, with **no device round trip** (`adb.cpp:1434-1445,1503-1537`).
- **forward / reverse.** The reply is a connect `OKAY` **then a second status** (`adb.cpp:1147-1154`). `tcp:0` also returns the allocated port.
- **`host:track-devices[-l|-proto-binary|-proto-text]`.** One socket; the whole `%04x`-prefixed list is re-sent on every state change, with no diff (`transport.cpp:670-785`).
- **`wait-for-<usb|local|any>-<state>`.** The server polls every 100 ms (`services.cpp:210-258`).
- **`host:kill`.** The server sends OKAY, then `exit(0)` at once (`adb.cpp:1283-1297`).

## Device transport (adbd) packets — `adb.h`, `types.h`
- **Header.** 24 bytes, 6×u32 LE: command, arg0, arg1, data_length, **data_check**, magic = command ^ 0xffffffff (`types.h:148-155`).
  - `data_check` is a **byte sum**, not a CRC32 (`adb.cpp:113-119`).
  - It is sent as 0 once the negotiated version is ≥ `A_VERSION_SKIP_CHECKSUM` 0x01000001 (`transport.cpp:623-629`).
  - It is **never verified on receive**: `check_header` checks only the magic and the length (`transport.cpp:1779-1793`).
- **Commands.** A_SYNC 0x434e5953 (obsolete), A_CNXN 0x4e584e43, A_OPEN, A_OKAY, A_CLSE, A_WRTE, A_AUTH, A_STLS (`adb.h:43-50`).
- **Payload.** A_VERSION is 0x01000001. MAX_PAYLOAD_V1 is 4 KiB (CNXN/AUTH before negotiation) and MAX_PAYLOAD is 1 MiB (`adb.h:34-59`).
  - Each side keeps the minimum of the two versions and of the two max payloads (`transport.cpp:1233-1236`).
- **CNXN banner.** `<device|host|recovery|…>::ro.product.name=…;ro.product.model=…;ro.product.device=…;features=a,b,…` (`adb.cpp:294-316`).
- **Flow control.** Without delayed_ack, each stream has **one A_WRTE in flight** until the peer sends A_OKAY (`sockets.cpp:240-253`).
- **delayed_ack.**
  - `A_OPEN.arg1` = the opener's window, 32 MiB (`INITIAL_DELAYED_ACK_BYTES`, `adb.h:37-39`).
  - `A_OKAY` carries an int32 payload of acked bytes (`adb.cpp:538-579`).
  - A non-zero `arg1` on a transport without delayed_ack, or a zero `arg1` on one with it, makes the receiver close the stream (`adb.cpp:504-511`).
- **Auth.** TOKEN(1) is 20 random bytes (`adb.h:104`). The host answers SIGNATURE(2) (RSA over the token, SHA-1 NID, `daemon/auth.cpp:182-217`), then RSAPUBLICKEY(3) to ask the user.
  - adbd sleeps 1 s after more than 256 failed signatures (`adb.cpp:471-485`).
  - TLS (A_STLS, version 0x01000000) is used for wireless debugging only. Over USB it is FATAL (`daemon/usb.cpp:240-243`).
- **USB ZLPs.** The host sends a zero-length packet when the length is a multiple of wMaxPacketSize (`client/adbusb/macos.cpp:208-213`, `client/usb_linux.cpp:449-453`). See `docs/dev/zero_length_packet.md`.

## Services (`daemon/services.cpp`; `docs/dev/services.md` is incomplete)
- **`shell:`** Defaults to a PTY when there is no command, raw when there is one.
  - **Raw without shell protocol becomes a PTY in raw mode** (`daemon/shell_service.cpp:832-847`).
  - The client side joins args with spaces, unescaped (`client/commandline.cpp:794-798`).
- **`exec:`** A PTY in raw mode, so the child has a controlling tty and gets SIGHUP on close. No exit code. The stock CLI always exits 0 (`daemon/services.cpp:398-400`, `client/commandline.cpp:1810-1835`).
- **`shell,v2[,raw|pty][,TERM=…]:`** (API ≥ 24). Stdout, stderr and exit are split.
  - The exit packet comes after all output (`daemon/shell_service.cpp:764-797`).
  - A start-up failure gives exit 126 (`daemon/shell_service.cpp:803-830`).
  - The client defaults to 255 when there is no exit packet (`client/commandline.cpp:297-323`).
- **adbd fork+execs `/system/bin/sh` for every `shell`/`exec` stream, and blocks its main loop until the exec has succeeded** (`daemon/shell_service.cpp:296-331,403-410`).
- **`abb:` / `abb_exec:`** (API ≥ 30). Args are `\0`-separated (`ABB_ARG_DELIMITER`, `adb.h:206`).
  - Commands are run in-process by the resident `abb` process (`cmdMain` library mode) and returned through an fd passed over SCM_RIGHTS (`daemon/abb_service.cpp:53-83`, `daemon/abb.cpp:72-113`).
  - **`abb:` always reports exit 1**: the in-process command's return value is dropped, and `pid_ = -1` skips `waitpid` (`daemon/shell_service.cpp:203,454-456,764-791`).
  - `abb_exec:` has no exit status, and its stderr is merged into stdout (`daemon/shell_service.cpp:441-443`).
- **`localabstract:` / `localreserved:` / `localfilesystem:` / `local:` / `tcp:<port>`** (localhost only on the device). Served with a synchronous `connect()` on adbd's main loop, with no fork (`services.cpp:83-95`, `socket_spec.cpp:228-264,336-358`).
- **Thread services.** `sync:`, `framebuffer:`, `root:`, `unroot:`, `tcpip:N`, `usb:`, `reconnect` and `spin` each get a socketpair and a new thread (`services.cpp:60-81`).
  - `root:`, `unroot:`, `tcpip:` and `usb:` restart adbd: it calls exit(0) when the stream closes (`sockets.cpp:352-354,495-499`).
- **Also present.**
  - `jdwp`, `track-jdwp`, `jdwp:<pid>`, `track-app` (protobuf).
  - `sink:N` / `source:N`, the link benchmark (`daemon/services.cpp:236-306`).
  - `remount:`, `reboot:`, `dev:`, `dev-raw:` (`daemon/services.cpp:334-389`).
  - `reverse:` (`daemon/services.cpp:101-116`).

## Shell v2 packet — `shell_protocol.h`
- **Frame.** `[u8 id][u32 LE len][data]` (`shell_protocol.h:44-108`).
- **Ids.** 0 stdin, 1 stdout, 2 stderr, 3 exit (1 byte), 4 close-stdin, 5 winsize, 255 invalid.
- **Buffer.** MAX_PAYLOAD.
- **winsize payload.** ASCII `"%dx%d,%dx%d"`: rows×cols, then xpixel×ypixel (`daemon/shell_service.cpp:687-697`).

## Sync — `file_sync_protocol.h`, `daemon/file_sync_service.cpp` (`docs/dev/sync.md` is v1-only and partly wrong)
- **Messages.** 8 bytes: a 4-char id + u32 LE. Path ≤ 1024 (`daemon/file_sync_service.cpp:812`).
- **The connection stays in sync mode** and serves requests one at a time until `QUIT` or an error (`daemon/file_sync_service.cpp:803-868`). `sync.md`'s "exited after each request" is wrong.
- **Request ids.** STAT, STA2, LST2, LIST, LIS2 (DENT/DNT2), SEND, SND2, RECV, RCV2, DATA, DONE, OKAY, FAIL, QUIT (`file_sync_protocol.h:23-40`).
- **SEND v1.**
  - `"path,mode"`, then DATA chunks, then DONE with len = mtime in seconds.
  - **A single OKAY at the end; chunks are not acked.**
  - adbd creates parent dirs itself and copies the user mode bits to group and other (`daemon/file_sync_service.cpp:361-372,533-535`).
  - There is no fsync.
- **SND2/RCV2.** The path is followed by a setup struct `{id, mode, flags}`. At most one compression flag. Flags: Brotli=1, LZ4=2, Zstd=4, DryRun=0x80000000 (`file_sync_protocol.h:94-120`, `daemon/file_sync_service.cpp:581-633`).
  - Device levels: Brotli quality 1, Zstd level 1 (`compression_utils.h:185,442`).
- **SYNC_DATA_MAX = 64 KiB** (`file_sync_protocol.h:146`).
- **Stock client behaviour (`client/file_sync_client.cpp`).**
  - Files < 64 KiB always go as **SEND v1, uncompressed, in one write** (`:577-621`).
  - Multi-file push is pipelined, with ≤ 128 deferred acks (`:806-848`).
  - Pull is serial: one RECV at a time and one LIST per dir (`:1547-1664`).
  - Default compression: push `Any` (zstd > lz4 > brotli), pull `None` (`client/commandline.cpp:2022,2036`).

## Feature flags (`transport.cpp:81-106`, `supported_features()` at `:1258-1310`)
- **Advertised by both sides.** shell_v2, cmd, stat_v2, ls_v2, fixed_push_mkdir, apex, abb, fixed_push_symlink_timestamp,
  abb_exec, remount_shell, track_app, sendrecv_v2 (+ _brotli, _lz4, _zstd, _dry_run_send), devicetracker_proto_format,
  devraw, app_info, server_status, track_mdns.
- **`delayed_ack`.** adbd always advertises it. The host advertises it only when its server was started with `ADB_BURST_MODE=1` (`transport.cpp:1251-1255,1299-1305`). A feature is used only if both sides list it (`transport.cpp:1329-1331`).
- **`auto_setup_adb_over_wifi`.** adbd only, behind an aconfig flag, and only on API ≥ 38 (`transport.cpp:1292-1298`).
- **`libusb` and `push_sync`.** Only in `host:host-features`; never exchanged with devices (`adb.cpp:1447-1456`).
- **Revision deltas.** At `main` @ 2025-03 the list still had `openscreen_mdns` and lacked `track_mdns`; r2 is the reverse. `ABB_ARG_DELIMETER` was renamed to `ABB_ARG_DELIMITER`.
- [M] Our emulator (Android 17 image) advertises `openscreen_mdns` and `track_mdns`, without `delayed_ack` or `auto_setup_adb_over_wifi`.
  - Its adbd (the com.android.adbd APEX) therefore matches neither source revision exactly.
  - The missing `auto_setup_adb_over_wifi` is expected on API 37.
  - The missing `delayed_ack` says nothing about adbd. If the list came from `adb features`, the CLI prints only features the host also supports (`client/commandline.cpp:2194-2203`). A host without `ADB_BURST_MODE=1` does not list `delayed_ack` (`transport.cpp:1299-1305`).
  - To see the device's full banner list, use raw `host-serial:<s>:features`, which the server answers from its cache (`adb.cpp:1434-1445`).

## Install (`client/adb_install.cpp`)
- **Streamed install.** With the `cmd` feature, install is streamed: `abb_exec:package\0install\0-S\0<size>` (or `exec:cmd package …` without abb_exec), then the raw APK bytes, then read until EOF; the reply must start with `Success` (`:152-247`).
- **Default flags cost one extra round trip.** Without explicit flags, stock first runs `abb_exec:settings get global enable_adb_incremental_install_default`, then tries incremental and falls back to streaming when there is no `.idsig` (`:388-416`, `client/incremental.cpp:118-152`).
- **Multi-APK.** `install-create`, then one **sequential** `install-write -S <size> <session> <name> -` connection per APK, then `install-commit`/`install-abandon` (`:563-667`).
- **Incremental** (`docs/dev/incremental-install.md`). Needs abb_exec plus a v4 signature (`.idsig`). A child `adb inc-server` serves blocks on demand (`client/incremental.cpp:272-435`).

## Existing Rust crates (crates.io, 2026-12-20)
| crate | version/date | license | scope | async | gaps |
|---|---|---|---|---|---|
| adb_client (cocool97) | 4.0.1, 2026-12-02, active | MIT | server client + direct USB(rusb)/TCP/TLS, mDNS | blocking | sync v1 only, no abb_exec, no delayed_ack |
| mozdevice | 0.5.5, 2026-06 | MPL-2.0 | server client | blocking | v1 sync, `shell:` only |
| forensic-adb | 0.8.1, 2025-03 | MPL-2.0 | tokio port of mozdevice | tokio | v1 sync |
| nusb | 0.2.9, 2026-10, active | Apache/MIT | pure-Rust USB | async | — |
| rusb | 0.9.4, 2024-04, stale | MIT | libusb bindings | no | — |

Gap: nobody does sync v2 with compression, abb_exec install, delayed_ack, or a tokio + nusb direct transport.

## Published throughput (`docs/dev/internals.md`, `docs/dev/delayed_ack.md`)
- **Pixel 8 over USB, 100 MiB, median.** sink 128 MiB/s, source 234, push 143, pull 190, dd-to-flash 122.
- **Burst mode** (delayed_ack, `ADB_BURST_MODE=1` on the server). A 10 GiB push over USB 3 went from ~202 to ~341 MB/s.
- Bulk transfer is bounded by the link, the flash, and the per-stream window, not by host CPU. x100 there is physically impossible.
- The window is the only lever on the client side: burst mode, or parallel streams [E]. See `aosp-adb-internals.md` §4.3.

## Why one `adb shell X` costs tens of ms (`client/adb_client.cpp`, `daemon/shell_service.cpp`)
1. Process spawn.
2. A new connect for `host:version`, then the client waits for the server to close it.
3. A new connect for `host:features`. The server answers from memory, with no device round trip, and the client caches it per process only.
4. A new connect for `host:tport`, then `shell,v2:`. Here the server waits for adbd's A_OKAY.
5. adbd fork+execs `/system/bin/sh` **on its main loop** and waits for the exec.
6. Output, then the exit packet, then the client waits for EOF.

That is three TCP connects to the server, at least two device round trips, and one fork+exec that serialises every other stream to that device.
