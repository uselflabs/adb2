# ADB protocol & ecosystem notes (researched 2026-12-20) — all [C]

Everything here is [C]: gathered by a research subagent from primary sources and not yet reproduced by tests,
except where marked [M]. Source revision: `refs/heads/main` @ `1cf2f017d312f73b3dc53bda85ef2610e35a80e9` (2025-03-25).
`main` is stale. The pinned verification target is `android-17.0.0_r2` (see `tools/upstream/PINNED`, ADR-0002), and
`tools/upstream/watch.sh refs/heads/main` lists the deltas. Known deltas (verified with grep at both revisions): r2 removes `openscreen_mdns`
from the feature list and adds `track_mdns` and `auto_setup_adb_over_wifi`. `ABB_ARG_DELIMETER` was renamed to `ABB_ARG_DELIMITER`.

Source of truth: AOSP `packages/modules/adb` @ main
(B = https://android.googlesource.com/platform/packages/modules/adb/+/refs/heads/main).
Old OVERVIEW.TXT/SERVICES.TXT/SYNC.TXT/protocol.txt moved to `docs/dev/{overview,services,sync,protocol}.md`.
Wire format truth lives in `adb.h`, `file_sync_protocol.h`, `shell_protocol.h` — prefer headers over docs (protocol.md still says 256K payload; adb.h says 1 MiB).

## Client ↔ server (smart socket, localhost:5037 by default)
- Request: 4-hex ASCII length + payload (`000Chost:version`). Reply `OKAY` | `FAIL`+4hex len+msg.
- `host:tport:serial:<s>` (or `usb|local|any`) → OKAY + 8 raw bytes LE TransportId; socket becomes a pipe to adbd.
  Legacy: `host:transport:<s>`, `host:transport-id:<id>`.
- Per-device host queries: `host-serial:<s>:<req>` (`features`, `get-state`, `forward`…).
- `host:track-devices[-proto-binary|-proto-text]` streams updates on one socket.

## Device transport (adbd) packets — B/adb.h
- 24-byte header, 6×u32 LE: command, arg0, arg1, data_length, data_crc32, magic=command^0xffffffff.
- A_CNXN 0x4e584e43, A_OPEN, A_OKAY, A_CLSE, A_WRTE, A_AUTH, A_STLS, A_SYNC.
- A_VERSION 0x01000001 → CRC optional. MAX_PAYLOAD_V1 4K (CNXN/AUTH), MAX_PAYLOAD 1 MiB.
- Auth: TOKEN(1) → SIGNATURE(2) → RSAPUBLICKEY(3). USB needs zero-length packets (docs/dev/zero_length_packet.md).

## Services (docs/dev/services.md)
- `shell:` PTY (mangles bytes) · `exec:` raw, no exit code · `shell,v2:` (API≥24) stdout/stderr/exit split.
- `abb:` / `abb_exec:` (API≥30): Binder `cmd` without forking sh; args `\0`-separated.
- Also `sync:`, `reverse:`, `tcp:`, `local:`, `jdwp`, `track-app`, `remount:`, `dev:`.

## Shell v2 packet — B/shell_protocol.h
`[u8 id][u32 LE len][data]`; ids 0 stdin,1 stdout,2 stderr,3 exit(1 byte),4 close-stdin,5 winsize.

## Sync — B/docs/dev/sync.md, B/file_sync_protocol.h
- 8-byte msgs: 4-char id + u32 LE. Path ≤1024.
- STAT/STA2/LST2, LIST/LIS2 (DENT/DNT2), SEND/SND2, RECV/RCV2, DATA, DONE, OKAY, FAIL, QUIT.
- SEND v1: `"path,mode"`, DATA chunks, DONE(len=mtime), single OKAY (chunks not acked).
- SND2/RCV2 flags: Brotli=1, LZ4=2, Zstd=4, DryRun=0x80000000.
- **SYNC_DATA_MAX = 64 KiB.** Stock client pipelines multi-file push with ≤128 deferred acks (client/file_sync_client.cpp).

## Feature flags (B/transport.cpp)
shell_v2, cmd, stat_v2, ls_v2, fixed_push_mkdir, apex, abb, fixed_push_symlink_timestamp, abb_exec,
remount_shell, track_app, sendrecv_v2(+_brotli/_lz4/_zstd/_dry_run_send), openscreen_mdns,
devicetracker_proto_format, devraw, app_info, server_status, delayed_ack (host only with ADB_BURST_MODE=1);
android-17.0.0_r2 instead has track_mdns and auto_setup_adb_over_wifi (device-side), and no openscreen_mdns.
[M] Our emulator (Android 17 image) advertises openscreen_mdns AND track_mdns, without delayed_ack or auto_setup_adb_over_wifi. It matches neither source revision exactly.

## Install (B/client/adb_install.cpp)
- `cmd` feature → streamed: `abb_exec:package\0install\0-S\0<size>` then raw APK bytes, read `Success…`.
- Multi-APK: install-create → per-APK `install-write -S <size> <session> <name> -` (separate conn) → install-commit/abandon.
- Incremental (docs/dev/incremental-install.md): needs abb_exec + v4 signature; host serves blocks on demand.

## Existing Rust crates (crates.io, 2026-12-20)
| crate | version/date | license | scope | async | gaps |
|---|---|---|---|---|---|
| adb_client (cocool97) | 4.0.1, 2026-12-02, active | MIT | server client + direct USB(rusb)/TCP/TLS, mDNS | blocking | sync v1 only, no abb_exec, no delayed_ack |
| mozdevice | 0.5.5, 2026-06 | MPL-2.0 | server client | blocking | v1 sync, `shell:` only |
| forensic-adb | 0.8.1, 2025-03 | MPL-2.0 | tokio port of mozdevice | tokio | v1 sync |
| nusb | 0.2.9, 2026-10, active | Apache/MIT | pure-Rust USB | async | — |
| rusb | 0.9.4, 2024-04, stale | MIT | libusb bindings | no | — |
Gap: nobody does sync v2+compression, abb_exec install, delayed_ack, tokio+nusb direct transport.

## Published throughput (B/docs/dev/internals.md, delayed_ack.md)
- Pixel 8 USB, 100 MiB median: sink 128 MiB/s, source 234, push 143, pull 190, dd-to-flash 122.
- Burst mode (delayed_ack) 10 GiB push USB-3: ~202 → ~341 MB/s.
→ Bulk transfer is bounded by link + flash, not host CPU. x100 there is physically impossible.

## Why one `adb shell X` costs tens of ms (client/adb_client.cpp)
process spawn → connect `host:version` → new connect `host-serial:…:features` (cached per-process only)
→ new connect `host:tport` + `shell,v2:` → adbd fork+exec /system/bin/sh. ≥3 TCP connects + device RTTs + fork.
