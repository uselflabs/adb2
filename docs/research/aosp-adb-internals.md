# How adb actually works: an internals map of AOSP adb, and where the time goes (researched 2026-12-21)

Refs #43. The question (user, 2026-12-21): "phân tích chuyên sâu cách adb làm và làm theo — đọc và hiểu bản chất của AOSP".
In other words: read the source, learn exactly how stock adb works, copy what must be copied, and improve on the rest without breaking the wire.

**Source.** AOSP at tag `android-17.0.0_r2`. The tag object is `8d973fd` (`tools/upstream/PINNED`) and points at commit
`9a91d7d1e4a7`. The same commit also carries the tags `android-cts-17.2_r1` and `android-vts-17.2_r1`. These are local shallow clones in
`~/Task/aosp-src/`. Nothing in this note was run on a device: it comes only from reading the source.

**Citation legend.**
- A bare path is relative to `packages/modules/adb`, for example `client/adb_client.cpp:286-298`.
- `sepolicy:` means `system/sepolicy`, and `native:` means `frameworks/native`.
- Line numbers are at the tag above.
- **Every bullet that carries a citation is [C].** [E] marks an inference from code or an estimate. [M] numbers come from this repo's saved runs, and the directory is cited.

**Method.** Three parallel read-only passes covered the client, the server and transport core, and the daemon with its SELinux policy. A fourth pass audited `docs/dev/*.md`.
- **Mechanical check, every citation:** the file exists and the cited range is inside it.
- **Re-read by hand with `sed -n`:** the citations behind the top findings, the §6 proposals and the §7.1 corrections.
- **Not re-read by hand:** most other citations, and most rows of the §7.2 audit table. Those come from the read-only passes and could be off by a few lines.

## Top findings

1. **adbd's main loop blocks for every `shell:` and `exec:` until fork+exec succeeds** (`daemon/shell_service.cpp:403-410`). [E] On a USB phone that stall is a sizeable part of the ≈27 ms that one fork+exec+run costs ([M] whole, `docs/research/call-latency.md`; the fork/exec split there is itself [E]). During it, every other stream to that device waits. `localabstract:` costs one synchronous `connect()` instead (`socket_spec.cpp:336-358`).
2. **Every stock stream is stop-and-wait** unless the server was started with `ADB_BURST_MODE=1`. Then it gets a 32 MiB window (`sockets.cpp:240-253`, `transport.cpp:1299-1305`). adbd always advertises `delayed_ack`; only the host gates it.
3. **`abb:` always reports exit 1, by construction.** The in-process command's return value is dropped and `pid_ = -1` skips `waitpid` (`daemon/shell_service.cpp:203,454-456,764-791`). `abb_exec:` has no status at all.
4. **`exec:` is a PTY in raw mode, not a pipe** (`daemon/shell_service.cpp:832-847`). [E] That likely explains #75's slow bulk reads.
5. **Stock opens a new server connection for each of `version`, `features` and `tport`.**
   - All three are answered from server memory (`adb.cpp:1434-1445,1497-1500`).
   - The client caches them per process only (`client/adb_client.cpp:340-366,429-445`).
   - After `version` it waits for the server to close the socket (`client/adb_client.cpp:286-298`).
6. **Pull is fully serial** (one RECV per file, one LIST per directory), although adbd's sync loop accepts queued requests (`client/file_sync_client.cpp:1547-1664`, `daemon/file_sync_service.cpp:862-866`). Small files are always pushed as uncompressed SEND v1 (`client/file_sync_client.cpp:577-621`).
7. **Default `adb install` makes a speculative `settings get` round trip, then tries incremental**, even when no `.idsig` exists (`client/adb_install.cpp:388-416`). `install-multiple` writes splits sequentially (`:563-667`).
8. **The host USB stack keeps one synchronous transfer in flight per direction.** This holds for usbfs on Linux and libadbusb, the new default on macOS and Windows (`client/usb_linux.cpp:72-82`, `client/adbusb/adb_usb_connection.cpp:21-77,125-136`). The device keeps 8×16 KiB in flight each way (`daemon/usb.cpp:62-66`).
9. **The server's looper runs one fd callback per wakeup** (`fdevent/fdevent.cpp:152-162`), uses poll (O(n)) on macOS, and looks up streams by linear scan (`sockets.cpp:48-77`). [E] This is fine for one call, and a cost for fleet mode.
10. **`wait-for-*` is a 100 ms server poll** (`services.cpp:210-258`). Server autostart waits up to 3 s for the USB scan before it says OK, and the client read has no timeout (`adb.cpp:1106-1121,1677-1680`).

---

## 0. One-page map

```
adb CLI process (one per command)          adb server (one per port, 5037)                      adbd (device)
-------------------------------            ------------------------------------                 -------------------------------
argv strcmp chain (commandline.cpp)        1 looper thread: fdevent (epoll on Linux,            1 looper thread (epoll)
  │ every request = NEW TCP connect          poll on macOS/Windows)                               │ A_OPEN handled inline:
  ▼                                        + 2 threads per transport (read, write)                │  shell/exec: fork+exec, waits
host:version ──► answered from memory      + reconnect, emulator-scanner, USB hotplug threads     │  abb: mutex + IPC to `abb`
host:features ─► cached atransport           │ smart socket: 4-hex len + service                   │  localabstract:/tcp: connect()
host:tport:… ──► OKAY + 8-byte id            │ host:* answered locally                             │  sync:/fb/root: new std::thread
  then device service ───────────────────►   │ device service → A_OPEN ─── USB/TCP ───────────►    ▼
shell v2 frames / sync frames / raw bytes    │ 1 outstanding A_WRTE per stream                     USB FunctionFS: 8×16 KiB aio
                                             │ (32 MiB window only with ADB_BURST_MODE=1)          reads + 8×16 KiB writes in flight
```

---

## 1. Client (the `adb` CLI process)

### 1.1 Argument parsing and dispatch
- Global options are parsed in a loop that stops at the first word it does not recognise. They are `server`, `nodaemon`, `fork-server`, `--reply-fd`, `--one-device`, `-s`, `-t`, `-d`, `-e`, `-a`, `-H`, `-P`, `-L` and `--exit-on-write-error` — `client/commandline.cpp:1569-1652`.
- `-sSERIAL` may be glued to the flag only when the serial starts with a digit. Any other glued value is an error — `client/commandline.cpp:1592-1600`.
- `-L` combined with `-H` or `-P` is fatal — `client/commandline.cpp:1654-1656`.
- Server address precedence: explicit `-L/-H/-P`, then `ADB_SERVER_SOCKET`, then `ANDROID_ADB_SERVER_ADDRESS` + `ANDROID_ADB_SERVER_PORT` — `client/commandline.cpp:1658-1669`. The default port is 5037 — `client/commandline.cpp:85`. With no host the spec is `tcp:PORT` (not `tcp:localhost:PORT`), on purpose — `client/commandline.cpp:1681-1685`.
- `ANDROID_SERIAL` is read only when none of `-d`, `-e` or `-s` was given. `-t` does not suppress it — `client/commandline.cpp:1702-1707`.
- There is no dispatch table. Subcommands are a long `strcmp` if/else chain — `client/commandline.cpp:1750-2258`. `wait-for-*` with trailing words falls through and runs the next command, as in `adb wait-for-device shell …` — `client/commandline.cpp:1731-1747`.

### 1.2 Server connection, version check, autostart (`client/adb_client.cpp`)
- **Every request opens a new loopback TCP connection** to the server — `client/adb_client.cpp:165`.
  - A connect failure returns -2 — `client/adb_client.cpp:165-169`.
  - A service that does not start with `host` gets a transport switch first — `client/adb_client.cpp:171-180`.
  - The request is sent as `%04x<service>`, and the client reads `OKAY` or `FAIL` — `client/adb_client.cpp:182-189`.
- The switch is `host:tport:serial:S`, `host:tport:usb|local|any` or the legacy `host:transport-id:N` — `client/adb_client.cpp:78-109`. `tport` answers OKAY plus **8 raw bytes of TransportId**. `transport-id:` answers nothing more — `client/adb_client.cpp:118-131` and `adb.cpp:1342-1359`.
- The public `adb_connect` always runs `adb_check_server_version` first. It runs once per process, under `std::call_once`, and nothing persists across invocations — `client/adb_client.cpp:340-366`.
- Version check sequence:
  1. Connect `host:version` — `client/adb_client.cpp:252`.
  2. If the server is local and down, print `* daemon not running; starting now at …` and run `launch_server` — `client/adb_client.cpp:259-278`.
  3. Otherwise read the `%04x` version, then **`ReadOrderlyShutdown`, which waits for the server to close the socket** — `client/adb_client.cpp:286-298`.
  4. On a mismatch, print `adb server version (%d) doesn't match this client (%d); killing...`, call `adb_kill_server()`, then `goto start_server` — `client/adb_client.cpp:330-333`.
  5. On Linux only, a newer local server makes the client re-exec the binary path recorded in `~/.android/adb.<port>` — `client/adb_client.cpp:308-328`.
  6. After an autostart the version is **not** checked again — `client/adb_client.cpp:276-280,337`.
- `ADB_SERVER_VERSION` is 41 — `adb.h:72`. It is sent as `%04x`, i.e. `0029` — `adb.cpp:1497-1499`.
- `launch_server` (POSIX):
  - It forks and execs `adb -L <spec> [-a] fork-server server --reply-fd N` — `adb.cpp:1068-1105`.
  - The parent then makes a **blocking `read` of `OK\n` from a pipe, with no client-side timeout** — `adb.cpp:1106-1121`.
  - The server writes `OK\n` only after `adb_wait_for_device_initialization()`, which waits **up to 3 s** for the USB scan and for USB transports to come online — `client/main.cpp:193-229` and `adb.cpp:1677-1680`.
  - The server also retries binding its listener every 100 ms for up to 0.5 s — `client/main.cpp:164-176`.
- Features are cached in a function-static `optional` under a mutex, so only per process — `client/adb_client.cpp:429-445`. The server answers `features` from its cached `atransport`, with **no device round trip** — `adb.cpp:1434-1445`.
- `CanUseFeature` needs the feature on **both** sides: the device's set and the host's `supported_features()` — `transport.cpp:1329-1331`.
- `kill-server`:
  - The client connects with no version check. A failed connect counts as success — `client/adb_client.cpp:195-233`.
  - The server runs `blame_kill` (Linux), sends `OKAY` and calls `exit(0)` straight away. `ADB_REJECT_KILL_SERVER=1` refuses the kill — `adb.cpp:1283-1297` and `client/main.cpp:120-123`.
  - At exit, an atexit hook closes the smart sockets and kicks all transports — `client/main.cpp:68-80`. [E] Packets still queued are dropped, because the writer thread returns on `stopped_` before popping — `transport.cpp:328-333`.
- Server socket connect: IPv4 first, then IPv6, with an explicit `bind` to loopback port 0 before `connect` — `sysdeps/posix/network.cpp:58-91`. Every `tcp:` connect sets keepalive and `TCP_NODELAY` — `socket_spec.cpp:262-269`.

### 1.3 `shell`, `exec-out`, `abb`
- `shell` fetches features first. `use_shell_protocol = CanUseFeature(shell_v2)` — `client/commandline.cpp:709-711`. Its getopt string is `+e:ntTx` — `client/commandline.cpp:721-752`.
- PTY decision:
  - `-T`, or a non-tty stdin, or a given command, means `raw` — `client/commandline.cpp:757-775`.
  - Without v2, only a PTY is possible — `client/commandline.cpp:783-792`.
- The service string is `shell[,v2][,TERM=$TERM][,raw|pty]:<cmd>` — `client/commandline.cpp:603-624`. Arguments are joined with a space and **not escaped** ("just like ssh(1)") — `client/commandline.cpp:794-798`.
- Without v2, a service string over 4 KiB (`MAX_PAYLOAD_V1`) is rejected — `client/commandline.cpp:638-641`.
- **A detached stdin-pump thread is always started** for `shell`, tty or not — `client/commandline.cpp:690-692`. So `adb shell cmd` reads the caller's stdin unless `-n` is given. Source TODOs admit the thread and fd are never cleaned up — `client/commandline.cpp:626-630,694-698`.
- v2 exit code:
  - It is byte 0 of the `kIdExit` packet. **If no exit packet arrives, the default is 255** (mirrors OpenSSH) — `client/commandline.cpp:297-323`.
  - The client keeps reading after the exit packet until EOF — `client/commandline.cpp:305-322`.
  - A failed write to stdout or stderr gives 128+SIGPIPE — `client/commandline.cpp:307-314`.
- Legacy and raw paths always return 0 — `client/commandline.cpp:328-351`.
- `exec-out`/`exec-in` use the service `exec:<cmd>`, copied through a 64 KiB buffer. They **always exit 0** — `client/commandline.cpp:1810-1835` and `client/commandline.cpp:394-436`. `copy_to_file` ignores `adb_write` errors on non-stdout fds — `client/commandline.cpp:425-427`.
- `abb` needs the `abb` feature. It sends `abb:` plus the args joined by `\0`, and runs them over the shell protocol — `client/commandline.cpp:805-828` and `adb.h:206`.
- `logcat` is `shell:export ANDROID_LOG_TAGS=…; exec logcat …`, sent through `send_shell_command`. On failure that helper prints `- waiting for device -`, runs `wait-for-device`, and retries forever — `client/commandline.cpp:1133-1189`.
- `emu` does **not** use the adb server. It opens TCP to `127.0.0.1:<console port>`, writes `auth <token>\n<cmd>\nquit\n` in one write, strips two `OK\r\n` lines and returns 0 — `client/console.cpp:67-190`.
- `root` and `unroot`:
  1. `get-state`.
  2. Open `root:` and read up to 256 bytes.
  3. If the reply contains "restarting", run `wait-for-disconnect` pinned to the transport id, then `wait-for-<state>` with a **12 s** client timeout — `client/commandline.cpp:1065-1131`.
- Plain `wait-for-*` has no client timeout — `client/commandline.cpp:1055-1061`.

### 1.4 Sync client: push, pull, sync (`client/file_sync_client.cpp`)
- `SyncConnection` reads the cached features (`stat_v2`, `ls_v2`, `sendrecv_v2`, the three compressions and dry-run), then calls `adb_connect("sync:")` — `client/file_sync_client.cpp:232-246`.
  - The chunk is `max = SYNC_DATA_MAX`, 64 KiB, with the comment "TODO: decide at runtime" — `client/file_sync_client.cpp:230` and `file_sync_protocol.h:146`.
- Its destructor sends `QUIT` and waits for an orderly close — `client/file_sync_client.cpp:253-264`. [E] That is one more device round trip per sync session.
- Compression:
  - `Any` resolves to Zstd, then LZ4, then Brotli, then None, using the features both sides share — `client/file_sync_client.cpp:275-288`.
  - CLI defaults: **push `Any`, pull `None`**, sync `Any` — `client/commandline.cpp:2022,2036,2061`.
  - `ADB_COMPRESSION` (0/1/any/none/brotli/lz4/zstd) applies first, then `-z ALGO` or `-Z` override it — `client/commandline.cpp:1306-1357`.
- **Small files (< 64 KiB) always go as `SEND` v1 and are never compressed.**
  - `SendSmallFile` packs `SEND(path,mode)` + `DATA` + `DONE(mtime)` into **one write** — `client/file_sync_client.cpp:577-621,1084-1093`.
  - Only dry-run takes the v2 path — `client/file_sync_client.cpp:580-583`.
- Large files: `SEND_V2` (`SyncRequest` + path + `{mode, flags}` in one write), then one write per 64 KiB `DATA` chunk, then `DONE` — `client/file_sync_client.cpp:356-406,631-732`.
- **Push pipelining:**
  - Every SEND is recorded in `deferred_acknowledgements_` — `client/file_sync_client.cpp:308-311`.
  - `ReadAcknowledgements` polls without blocking, and blocks only when `read_all` is set or **128** acks are outstanding — `client/file_sync_client.cpp:806-848`.
  - The 128 is derived from adbd's ~212992-byte socket buffer — `client/file_sync_client.cpp:807-812`.
  - A directory push is pipelined and ends with one blocking drain — `client/file_sync_client.cpp:1427-1443`.
  - A single-file `push --sync` blocks per file — `client/file_sync_client.cpp:1099`.
  - `adb sync`, and push `--sync` of a directory, send **all** `LSTAT`s first, then read all replies, then skip files whose size and mtime match — `client/file_sync_client.cpp:1408-1423`.
- **Pull has no pipelining:**
  - One `RECV` at a time — `client/file_sync_client.cpp:1641-1664`.
  - One `LIST` round trip per directory, recursively, and an extra stat per symlink — `client/file_sync_client.cpp:1547-1608`.
  - Each source is statted over the wire first — `client/file_sync_client.cpp:1716-1728`.
  - Two reads per DATA chunk — `client/file_sync_client.cpp:1157-1264`.
- There is no mkdir request in the protocol; adbd creates parent directories itself on SEND. The client runs `shell mkdir` only on pre-P devices that lack `fixed_push_mkdir` — `client/file_sync_client.cpp:1371-1406`.
- Any write failure `_exit(1)`s the client — `client/file_sync_client.cpp:978-997`. A protocol fault in `FinishStat` is `PLOG(FATAL)` — `client/file_sync_client.cpp:476-508`.

### 1.5 Install (`client/adb_install.cpp`, `fastdeploy.cpp`, `incremental*.cpp`)
- The mode is STREAM if the device has the `cmd` feature, else PUSH — `client/adb_install.cpp:60-66`. Commands go to `abb_exec:package\0…` if `abb_exec` is available, else to `exec:cmd package …` — `client/adb_install.cpp:152-159,208-220`.
- **Default `adb install x.apk` costs an extra device round trip:**
  - With no `--incremental`/`--no-incremental` flag and no `ADB_INSTALL_DEFAULT_INCREMENTAL`, the client runs `abb_exec:settings get global enable_adb_incremental_install_default`. The source comment reads "looking for an excuse to not to use incremental" — `client/adb_install.cpp:388-407`.
  - It then tries incremental silently. That needs `<apk>.idsig` for every APK; without one it falls back to streaming — `client/adb_install.cpp:413-416,524-527` and `client/incremental.cpp:118-152,295-315`.
  - [E] So a plain install with no `.idsig` makes one wasted `abb_exec` call, then streams.
- Streamed install: `package install <args> -S <size>`, the body sent in 64 KiB chunks, then the reply read until EOF, which must start with `Success` — `client/adb_install.cpp:138-150,208-247`.
- `install-multiple`: `install-create`, then **one sequential `install-write` connection per APK**, then `install-commit`. That is N+2 device service opens — `client/adb_install.cpp:563-667`.
- `install-multi-package` adds a parent session and `install-add-session` — `client/adb_install.cpp:746-958`.
- `--fastdeploy` needs API ≥ 24, read with a shell `getprop`. It pushes `deployagent`, runs `deployagent dump`, and applies the patch through `shell:…deployagent apply` — `client/fastdeploy.cpp:44-120,219-308`.
- Incremental:
  - The service is `abb_exec:package\0install-incremental\0…` — `client/incremental.cpp:272-293`.
  - The client spawns a child `adb inc-server` that can outlive it — `client/incremental.cpp:380-435`.
  - The server uses a 128 KiB buffer, a 5-minute poll and LZ4 per block — `client/incremental_server.cpp:48-55`.

### 1.6 forward/reverse, connect/pair, mdns, track-devices
- forward uses `host…:forward:[norebind:]L;R`, reverse uses `reverse:forward:…`. Both are sent with `force_switch`, and the client then reads a **second** status: "1st OKAY is connect, 2nd OKAY is status". A `tcp:0` reply includes the allocated port — `client/commandline.cpp:1902-1959` and `adb.cpp:1147-1154`.
- `connect`, `disconnect` and `pair` map to `host:connect:`, `host:disconnect:` and `host:pair:<code>:<host>`. The server runs each on a dedicated thread — `client/commandline.cpp:1776-1805` and `services.cpp:276-296`.
- `track-devices`, `-l`, `-proto-text` and `-proto-binary` — `services.cpp:268-275`. The server re-sends the **whole list** (with a `%04x` prefix) to every tracker on every state change, with no diffing — `transport.cpp:670-785,1133-1140`.
- `devices -l` line format: `%-22s %s`, then devpath, `product:`, `model:`, `device:`, and ` transport_id:N` last — `transport.cpp:1476-1535`.
- mDNS is turned off by `ADB_MDNS=0` — `client/mdns_utils.cpp:77-79`. The default auto-connect allowlist is `adb-tls-connect` — `adb_mdns.cpp:36-66`.

---

## 2. Server (the host daemon)

### 2.1 Threads and the event loop
- The server runs one looper thread. Context is **epoll on Linux and poll everywhere else** (macOS, Windows/WSAPoll) — `fdevent/fdevent.cpp:201-207` and `sysdeps_win32.cpp:614-660`. Registration is level-triggered — `fdevent/fdevent_epoll.cpp:62-77`.
- Work from other threads is queued with `fdevent_run_on_looper` (mutex + deque) and the looper is woken with an eventfd or socketpair write — `fdevent/fdevent.cpp:187-194,252-254`.
- **`HandleEvents` invokes only the first still-installed fd callback per wakeup, then `break`s** — `fdevent/fdevent.cpp:152-162`.
  - [E] With N ready fds, the loop pays N `epoll_wait`/`poll` calls, not one.
  - [E] On top of that, the poll backend rebuilds the pollfd vector every iteration (`fdevent/fdevent_poll.cpp:114-135`), so the macOS server costs O(N fds) per event.
  - This matters for many concurrent streams (fleet mode, M7). It does not matter for one call.
- Each transport has exactly **two threads**, a reader and a writer (`BlockingConnectionAdapter`) — `transport.cpp:314-377`.
  - The write queue is an **unbounded** deque, and `Write()` always returns true, so there is no backpressure below the socket layer — `transport.cpp:446-454`.
  - The writer pops one packet per wakeup — `transport.cpp:322-341`.
- Other long-lived threads: the reconnect handler (first retry at +250 ms, then every 3 s, at most 20 times) — `transport.cpp:149-151,192`; the emulator scanner; USB hotplug.
  - Each `wait-for`, `connect:` and `pair:` request gets its own thread — `services.cpp:60-81,276-296`.

### 2.2 Packets, ids and copies
- `amessage` is six u32 LE fields: command, arg0, arg1, data_length, **data_check**, magic — `types.h:148-155`.
  - `magic = command ^ 0xffffffff`.
  - `data_check` is a **byte sum** (`calculate_apacket_checksum`, `adb.cpp:113-119`), not a CRC32. It is set to 0 once `protocol_version >= A_VERSION_SKIP_CHECKSUM` (0x01000001) — `transport.cpp:623-629`.
  - **Receivers never verify it.** `check_header` checks only the magic and `data_length <= max_payload` — `transport.cpp:1779-1793`.
- CNXN:
  - CNXN carries `arg0=A_VERSION`, `arg1=max_payload` — `adb.cpp:327-349`.
  - Both sides take the minimum of the two versions and the two payload sizes — `transport.cpp:1233-1236`.
  - The banner is `<type>::ro.product.name=…;ro.product.model=…;ro.product.device=…;features=a,b,…` — `adb.cpp:294-316`.
  - `parse_banner` resets features first and ignores unknown keys — `adb.cpp:351-405`.
- Allocation: `get_apacket` is `new apacket`, with no pool — `adb.cpp:175-188`. `Block` is `new char[size]` — `types.h:128-140`.
  - **Every read event on a local socket allocates a fresh `max_payload` (1 MiB) Block** — `sockets.cpp:183-193`. The source TODO says "Should we be getting blocks from a free list?" — `transport_fd.cpp:95`.
- Copies, host to device:
  - `read()` from the client socket into the Block is the only user-space copy — `sockets.cpp:183-212`.
  - The Block is then moved into the apacket and the write deque — `sockets.cpp:521` and `transport.cpp:446-454`.
  - The writer does **two transfers, header then payload** — `client/adbusb/adb_usb_connection.cpp:63-77` and `transport.cpp:505-519`.
  - Copies, device to host: two reads into a fresh Block, `run_on_looper`, a move into the socket's IOVector, then `writev` — `transport.cpp:484-503,1209-1223` and `sockets.cpp:120-139`.
  - [E] So the payload is copied once in user space each way. It is not zero-copy, but copying is not the bottleneck.
- Stream ids:
  - `local_socket_next_id++` starts at 1 and is FATAL on wrap — `sockets.cpp:49,79-90`.
  - `find_local_socket` is a **linear scan of a vector** under a recursive lock, run on every WRTE, OKAY and CLSE — `sockets.cpp:48-77`.
  - The transport list is a `std::list`, with "TODO: unordered_map" — `transport.cpp:74-79`.
- Smart socket:
  - It parses a 4-hex length; a length of 0 or more than `MAX_PAYLOAD` fails — `sockets.cpp:639-680,826-835`.
  - Prefixes: `host-serial:`, `host-transport-id:`, `host-usb:`, `host-local:`, `host:` — `sockets.cpp:853-877`.
  - For a device service, the server sends A_OPEN and **answers OKAY or FAIL to the client only after the device replies** — `sockets.cpp:879-973,620-637`.
  - An accepted client socket gets `SO_RCVBUF = 64 KiB` (`CHUNK_SIZE`) — `adb_listeners.cpp:80-93`.

### 2.3 Flow control: the one-WRTE window, and delayed_ack
- In legacy mode, after sending one `A_WRTE` the local socket **removes FDE_READ** and waits for `A_OKAY` — `sockets.cpp:240-253,457-459`. Each stream has exactly one packet (≤ 1 MiB) in flight.
- `delayed_ack`:
  - `A_OPEN.arg1` carries the opener's receive window, `INITIAL_DELAYED_ACK_BYTES` = **32 MiB** — `adb.h:37-39` and `sockets.cpp:600-603`.
  - The receiver answers `A_OKAY` with the same window — `adb.cpp:538-543`.
  - Each later `A_OKAY` carries an int32 credit: the bytes the receiver has flushed to its local fd. It may be negative — `adb.cpp:553-579` and `sockets.cpp:142-164`.
  - Reading stops only when `available_send_bytes <= 0` — `sockets.cpp:241-247,447-456`.
  - If `arg1 != 0` does not match whether the transport supports delayed ack, the receiver **closes** the stream — `adb.cpp:504-511`.
- **The host advertises `delayed_ack` only when `ADB_BURST_MODE=1` is set when the server starts. adbd always advertises it** — `transport.cpp:1251-1255,1299-1305`. `server-status` reports `burst_mode` — `adb.cpp:1389`.
  - [E] So by default every stock stream is stop-and-wait, and its throughput is bounded by about `max_payload / RTT_including_device_write`.
  - [C] The burst-mode result is a 10 GiB USB-3 push going from ~202 to ~341 MB/s (`docs/dev/delayed_ack.md:84-108`).

### 2.4 Host requests answered without the device
- These are answered from memory:
  - `version` — `adb.cpp:1497-1500`
  - `features` and `host-features` — `adb.cpp:1434-1456`. `host-features` adds `libusb` (when on) and `push_sync`; those two are never sent to devices.
  - `devices` and `devices-l` — `adb.cpp:1401-1413`
  - `get-state`, `get-serialno`, `get-devpath` — `adb.cpp:1503-1537`
  - forward listing — `adb.cpp:1617-1630`
  - `server-status` (protobuf, including the USB backend) — `adb.cpp:1362-1398`
- `host:emulator:<port>` (sent by emulators) spawns a connect thread and sends **no reply** — `adb.cpp:1540-1553`.
- **`wait-for-<transport>-<state>` polls `acquire_one_transport` every 100 ms**, using `adb_poll(fd, 100)` on the client fd as the sleep — `services.cpp:210-258`.
  - [E] So a state change is noticed up to 100 ms late.
  - An ambiguous match fails immediately — `services.cpp:217-223`.
- `acquire_one_transport` scans the list linearly under `transport_lock` — `transport.cpp:973-1080`.
- On the host, an incoming device-side `A_OPEN` whose target is not in the reverse config is **`LOG(FATAL)`**, which aborts the server — `adb.cpp:519-528`.

### 2.5 Transports and USB backends
- Backend selection:
  - `ADB_USB=0` turns USB off — `adb.cpp:1257-1259`. `ADB_LIBUSB=1` forces libusb — `client/transport_usb.cpp:180-186`.
  - Otherwise **macOS and Windows use the new `libadbusb` backend by default** (`ADB_USB_LEGACY=1` reverts), while **Linux always uses native usbfs** (`usb_linux.cpp`) — `client/adbusb/adb_usb_connection.cpp:125-136`.
  - The README gives libusb's macOS ZLP bug and Windows hotplug crashes as the reasons for the switch — `client/adbusb/README.md:22-45`.
- libadbusb reads synchronously: the header, then exactly `data_length`, with **no read-ahead and no URB pipelining** — `client/adbusb/adb_usb_connection.cpp:21-77`.
  - macOS uses IOKit `WritePipe`/`ReadPipe` synchronously, with a ZLP when the length is a multiple of `wMaxPacketSize` — `client/adbusb/macos.cpp:185-262,208-213`.
  - Windows uses WinUSB synchronously, with the `SHORT_PACKET_TERMINATE` policy — `client/adbusb/windows.cpp:253-280,660-667`.
- Linux usbfs: **one URB in and one URB out per device, fully synchronous**, with a 5 s write timeout — `client/usb_linux.cpp:72-82,312-412,335-349`. Hotplug comes from netlink — `client/usb_linux.cpp:659-737`.
- Legacy backends rescan every 1 s (`client/usb_osx.cpp:517-532`, `client/usb_windows.cpp:167-176`). The libusb hotplug thread falls back to a 1 s sleep — `client/usb_libusb_hotplug.cpp:112-150`.
- TCP and emulator transports use `FdConnection` (two blocking `ReadFdExactly`/`WriteFdExactly` calls per packet) inside `BlockingConnectionAdapter` — `transport.cpp:484-519` and `client/transport_emulator.cpp:255-303`.
  - The `NonblockingFdConnection` (writev, 1 MiB reads) is used only by the benchmark — `transport_fd.cpp:46-241`.
- Emulator discovery:
  - The server scans even ports 5555–5585 (16 emulators) **once at server start**. It then retries only ports that were just kicked, 60 times at 1 s intervals — `client/transport_emulator.cpp:48-70,184-247`.
  - After that, emulators announce themselves with `host:emulator:<port>`. `ADB_LOCAL_TRANSPORT_MAX_PORT` widens the scan. `ADB_EMU=0` turns it off — `client/main.cpp:157-160`.
- `adb connect` waits up to 10 s for CNXN — `transport.cpp:1578-1636`.

---

## 3. Daemon (adbd)

### 3.1 Start-up, privileges, transports
- init runs adbd as root with `seclabel u:r:adbd:s0` — `apex/adbd.rc:1-8`.
  - `should_drop_privileges()`: `ro.secure` decides by default; `ro.debuggable` together with `service.adb.root=1` keeps root — `daemon/main.cpp:80-98`.
  - When it drops, minijail moves to uid `AID_SHELL`, with supplementary groups LOG, INPUT, INET, SDCARD_*, READPROC, EXT_DATA_RW and others, then clears all capabilities — `daemon/main.cpp:118-167`.
  - Root mode switches to `u:r:su:s0` — `daemon/main.cpp:176-186`.
- `auth_required` defaults to true. On debuggable or orange-state builds it follows `ro.adb.secure` — `daemon/auth.cpp:82` and `daemon/main.cpp:271-283`.
- Transports:
  - USB FunctionFS starts if `/dev/usb-ffs/adb/ep0` exists — `daemon/main.cpp:312-316`.
  - TCP uses `service.adb.tcp.port` or `persist.adb.tcp.port`, plus vsock on the same port; without USB the default is 5555 — `daemon/main.cpp:203-231`.
  - Then `init_jdwp()` and a single `fdevent_loop()` — `daemon/main.cpp:325-329`.
- `root:`, `unroot:`, `tcpip:` and `usb:` set a property and mark their socket `exit_on_close`. **adbd then calls `exit(0)` and init restarts it** — `daemon/restart_service.cpp:29-70` and `sockets.cpp:352-354,495-499`.

### 3.2 Service dispatch (`daemon/services.cpp`, `services.cpp`, `sockets.cpp`)
Every A_OPEN is handled on the looper: `HandleRead` → `fdevent_run_on_looper(handle_packet)` → `create_local_service_socket` — `transport.cpp:1209-1220`, `adb.cpp:499-545` and `sockets.cpp:478-484`.

| Service | How it runs | Blocks the looper on | Cite |
|---|---|---|---|
| `jdwp`, `track-jdwp`, `track-app`, `sink:N`, `source:N` | asocket inside adbd | — (`jdwp:<pid>` reads a cgroup freezer file) | `daemon/services.cpp:284-306`, `daemon/jdwp_service.cpp:314-341` |
| `localabstract:`, `localreserved:`, `localfilesystem:`, `local:`, `tcp:<port>` (localhost only) | `socket_spec_connect` | a **synchronous `connect()`** (no fork) | `services.cpp:83-95`, `socket_spec.cpp:70-80,228-264,336-358` |
| `shell…`, `exec:` | `ShellService` / `StartSubprocess` | **fork + blocking read until the child has exec'd** | `daemon/services.cpp:396-400`, `daemon/shell_service.cpp:296-331,403-410` |
| `remount:`, `reboot:`, `backup:`, `restore:`, `{dis,en}able-verity:` | `StartSubprocess(/system/bin/…)` | same as shell | `daemon/services.cpp:334-356` |
| `abb:`, `abb_exec:` | IPC to the resident `abb` process | mutex + blocking send/`recvmsg` of an fd | `daemon/services.cpp:320-321`, `daemon/abb_service.cpp:40-83` |
| `sync:`, `framebuffer:`, `root:`, `unroot:`, `tcpip:`, `usb:`, `reconnect`, `spin` | `create_service_thread`: a socketpair + a detached `std::thread` | thread creation only | `daemon/services.cpp:332-367,401-410`, `services.cpp:60-81` |
| `dev:`, `dev-raw:` | `open()` (+ termios) inline | `open()` | `daemon/services.cpp:371-389` |
| `reverse:` | `handle_forward_request` inline | listener setup | `daemon/services.cpp:101-116,403-404` |

- On the device, `tcp:` connects only to localhost; any other host is "adbd does not support arbitrary tcp connections" — `socket_spec.cpp:228-229,250-253`.
- `sink:N` and `source:N` move N bytes without touching any fd. They are AOSP's own link benchmark, reachable with `adb raw sink:N` — `daemon/services.cpp:236-282` and `benchmark_device.py:70-103`.
- Every open logs `adbd service requested` — `daemon/services.cpp:316`.

### 3.3 Shell service (`daemon/shell_service.cpp`)
- Defaults: an empty command means PTY, a command means raw; the protocol is none and TERM is `dumb`. The options `raw`, `pty`, `v2` and `TERM=` override these — `daemon/services.cpp:135-151`.
- **Raw without the shell protocol is turned into a PTY in raw mode** (`make_pty_raw`), so that SIGHUP reaches children such as screenrecord when the client goes away — `daemon/shell_service.cpp:832-847`. This covers `exec:`, and `shell:cmd` on a device without v2. [E] `exec:` therefore has a controlling terminal: `isatty(1)` is true in the child.
- Before forking, adbd builds the environment: `environ` plus HOME, HOSTNAME, LOGNAME, SHELL, `TMPDIR=/data/local/tmp`, USER and TERM — `daemon/shell_service.cpp:226-281`.
- It is `fork()`, not vfork — `daemon/shell_service.cpp:296-328`. The child:
  - calls `setsid`, `dup2`s the fds, resets SIGPIPE and writes `oom_score_adj=-950` — `daemon/shell_service.cpp:337-367`;
  - execs `sh -c cmd`, or `-/system/bin/sh` for a login shell — `daemon/shell_service.cpp:387-396`.
- **The parent blocks on a CLOEXEC error socket until the exec succeeds**, all inside `daemon_service_to_fd`, i.e. on the looper — `daemon/shell_service.cpp:403-410`.
  - [M] On a USB phone a whole fork+exec+run of `getprop` costs ≈27 ms (`docs/research/call-latency.md`, `bench/results/adb2-usb/20261220-210416`). [E] The looper stall is the fork+exec part of that, an upper bound; call-latency.md's own fork/exec split is [E].
  - [E] Every other stream on that device stalls for that time.
- Each subprocess gets one detached thread. In v2 the thread `poll()`s stdin/out, stderr and the protocol fd. Without the protocol the thread only waits for the child — `daemon/shell_service.cpp:502-560,563-671`.
- **Exit-code packet ordering:**
  - `kIdExit` (1 byte: `WEXITSTATUS`, `0x80|signal`, or 1 by default) is written **after** all streams have closed — `daemon/shell_service.cpp:764-797`.
  - A start-up failure sends stderr text plus exit **126** — `daemon/shell_service.cpp:803-830`.
  - `kIdCloseStdin` does `shutdown(SHUT_WR)` in raw mode only — `daemon/shell_service.cpp:702-719`.
  - Window size is ASCII `"%dx%d,%dx%d"` passed to `TIOCSWINSZ` — `daemon/shell_service.cpp:687-697`.
- Shell protocol frame: `[u8 id][u32 LE len][data]`; ids 0 stdin, 1 stdout, 2 stderr, 3 exit, 4 close-stdin, 5 winsize, 255 invalid; buffer `MAX_PAYLOAD` — `shell_protocol.h:44-108`. One output `read` becomes one packet — `daemon/shell_service.cpp:743-761`.

### 3.4 abb: the resident binder bridge, and why `abb:` always exits 1
- adbd keeps one global `AbbProcess`. It is started lazily as `sh -c abb` over a **socketpair** (not a PTY), guarded by a mutex — `daemon/abb_service.cpp:27-38,75-83`.
- Per request, adbd sends the service string as a protocol string and waits for 1 byte plus an fd over `SCM_RIGHTS` — `daemon/abb_service.cpp:53-67`.
- `abb` runs `cmdMain(argv, …, RunMode::kLibrary)` **in-process**, on its own thread, with 4 MiB socket buffers. `abb:` uses the shell protocol and `abb_exec:` none, and args are split on `\0` — `daemon/abb.cpp:51-113`. The library looks up the binder service and calls `IBinder::shellCommand` — `native:cmds/cmd/cmd.cpp:205-262`.
- **Root cause of the exit-code bug:**
  - `ExecInProcess` throws away `command()`'s return value — `daemon/shell_service.cpp:454-456`.
  - The in-process subprocess keeps `pid_ = -1` — `daemon/shell_service.cpp:203`.
  - `WaitForExit` therefore skips `waitpid` and sends its default `exit_code = 1` — `daemon/shell_service.cpp:764-791`.
  - [C, consistent with] the [M] observation in #57 that `abb:` exits 1 for every command on Android 17.
  - `abb_exec:` has no exit channel at all, and its stderr is a `dup` of stdout — `daemon/shell_service.cpp:441-443`.

### 3.5 File sync service (`daemon/file_sync_service.cpp`)
- `sync:` runs on its own thread. Its socketpair gets `SO_SNDBUF` 4 MiB (`LINUX_MAX_SOCKET_SIZE`) — `services.cpp:68-75`.
- The service is a **serial request loop until `QUIT` or an error**, reusing one 64 KiB buffer — `daemon/file_sync_service.cpp:803-868`. The path limit is 1024 — `daemon/file_sync_service.cpp:812`.
- Per file on SEND:
  - `lstat`, then unlink regular files and symlinks — `daemon/file_sync_service.cpp:517-525`.
  - `open(O_CREAT|O_EXCL)`; on ENOENT it runs `secure_mkdirs`, which does `mkdir`, `chown` and `restorecon` per path component — `daemon/file_sync_service.cpp:107-145,361-372`.
  - Then `fchown`, `selinux_android_restorecon`, `fchmod`, `posix_fadvise` and `setxattr security.capability` — `daemon/file_sync_service.cpp:377-415`.
- Per DATA chunk: read the 8-byte header, allocate a **new `Block(size)`**, read the payload, decode, and write — `daemon/file_sync_service.cpp:306-346`.
- **No `fsync` anywhere** in the file. The mtime comes from `DONE` and is applied with `lutimes`, at second precision — `daemon/file_sync_service.cpp:309-310,552-557`.
- After a failure, adbd keeps reading and discarding DATA until DONE — `daemon/file_sync_service.cpp:421-453`.
- v2 SEND accepts at most one compression flag; unknown flags FAIL — `daemon/file_sync_service.cpp:581-633`. RECV v2 has no dry-run — `daemon/file_sync_service.cpp:730-774`.
- Compression levels are Brotli quality 1 and Zstd level 1; LZ4 uses the frame API — `compression_utils.h:185,288-357,442`.

### 3.6 Other device services
- `framebuffer:`
  - adbd forks and execs `screencap` on a thread and reads its 4×u32 header (w, h, format, colorspace) — `daemon/framebuffer_service.cpp:60-95`.
  - It sends a packed `fbinfo` header (`DDMS_RAWIMAGE_VERSION 2`, 14 u32 fields) — `daemon/framebuffer_service.cpp:42-58`.
  - It then relays the raw pixels in **640-byte** read/write pairs — `daemon/framebuffer_service.cpp:172-187`.
- JDWP: a `jdwp-control` SEQPACKET abstract socket. `jdwp:<pid>` works only for debuggable processes and passes a socketpair end to ART with `SCM_RIGHTS` — `daemon/jdwp_service.cpp:286,343-376,560-574` and `libs/adbconnection/adbconnection_server.cpp:76-140`.
- Watchdog: `persist.adb.watchdog` arms `alarm()` only while there are no connections. When it fires, adbd execs `reboot bootloader` (default 600 s) — `daemon/watchdog.cpp:33-130`.

### 3.7 USB FunctionFS and TCP on the device
- Endpoints are ep0, ep1 (OUT) and ep2 (IN). Max packet size is 64 at full speed, 512 at high speed and 1024 at SuperSpeed, with SS `bMaxBurst=4` — `daemon/usb_ffs.cpp:32-34,189,201`.
- Kernel AIO through raw syscalls (`io_submit`, `io_getevents`, eventfd completion) — `daemon/usb.cpp:113-114,476-490,588,653`.
  - **`kUsbReadQueueDepth=8`, `kUsbReadSize=16384`, `kUsbWriteQueueDepth=8`, `kUsbWriteSize=16384`** — `daemon/usb.cpp:62-66`.
  - Each write sends the header as its own IOCB and splits the payload into 16 KiB IOCBs — `daemon/usb.cpp:180-212,631-661`.
- `USB_FFS_NUM_BUFS` exists but is unused, and the daemon has no explicit ZLP code — `daemon/usb_ffs.cpp:36-39`.
- [E] The device side can keep up to 128 KiB in flight in each direction. The host side (§2.5) keeps one transfer in flight. With legacy flow control, each stream also stops after one ≤1 MiB packet until the device's OKAY arrives.
- TCP: one `server_socket` thread per address. Each accepted connection gets `TCP_NODELAY` and its own reader and writer threads — `daemon/transport_socket_server.cpp:105-161`.

### 3.8 Auth, TLS, pairing
- After CNXN, adbd sends STLS if TLS is in use. Otherwise it sends CNXN when auth is off, or an AUTH TOKEN of 20 bytes from `/dev/urandom` — `adb.cpp:420-431`, `adb.h:104` and `daemon/auth.cpp:219-224`.
- SIGNATURE is checked with `RSA_verify(NID_sha1)` against every key. **After more than 256 failures adbd sleeps 1 s on the main thread** — `adb.cpp:471-485` and `daemon/auth.cpp:182-217`.
- The keys come from `/adb_keys` and `/data/misc/adb/adb_keys`, re-read on every attempt — `native:libs/adbd_auth/adbd_auth.cpp:417-439`.
- TLS (wireless debugging) is 1.3 only, with the keying-material label `adb-label` — `tls/tls_connection.cpp:37,217-218`. TLS over USB is FATAL "Not supported yet" — `daemon/usb.cpp:240-243`.
- Pairing uses SPAKE2 with the names `adb pair client` / `adb pair server` — `pairing_auth/pairing_auth.cpp:37-38`.

### 3.9 SELinux: what a `/data/local/tmp` helper can do
- adbd runs as `adbd`. Exec of `/system/bin/sh` auto-transitions to `shell` — `sepolicy:private/adbd.te:3-9`.
- The shell domain may execute files in `shell_data_file` (`/data/local/tmp`) — `sepolicy:private/shell.te:340-343`.
- Every domain may create, bind, listen and connect `self:unix_stream_socket` — `sepolicy:private/domain.te:30`. adbd may connect to appdomain stream sockets, and shell is an appdomain — `sepolicy:private/adbd.te:127-129` and `sepolicy:private/shell.te:26`.
  - [E] So `localabstract:` from the host into a shell-domain helper is allowed. This is the route behind #56/#59, and agent-cold-start.md measured it working.
- shell is a `net_domain`, so it can bind and connect any TCP port — `sepolicy:private/net.te:2-4,29-33`.
- shell can read much of `/proc` and every `/proc/<pid>` — `sepolicy:private/shell.te:428-470`.
- shell can find most binder services, except a deny-list — `sepolicy:private/shell.te:389-420`.
- shell may only `ptrace` itself — `sepolicy:private/shell.te:483`. It may read input devices but **never** write them — `sepolicy:private/shell.te:373-374,595`.

---

## 4. Where the time goes

### 4.1 Round trips per command (stock CLI)
| Command | Server connections | Device service opens | Device round trips | Notes |
|---|---:|---:|---|---|
| `adb devices` | 2 (`version`, `devices`) | 0 | 0 | `client/commandline.cpp:1750-1766` |
| `adb shell true` | 3 (`version`, `features`, `tport`+service) | 1 | OPEN→OKAY, then stdout/exit, then CLSE | the client OKAY waits for the device (`sockets.cpp:620-637`); fork+exec blocks adbd (`daemon/shell_service.cpp:403-410`) |
| `adb push small /data/local/tmp` | 3 | 1 (`sync:`) | OPEN, `STAT_V2` of the destination, SEND+OKAY, QUIT+close | `client/file_sync_client.cpp:1458-1544,253-264` |
| `adb pull f` | 3 | 1 | OPEN, a stat per source, RECV…DONE, QUIT | serial per file (`client/file_sync_client.cpp:1641-1728`) |
| `adb install x.apk` (no flags, no .idsig) | 4 | 2 (`abb_exec:settings get …`, `abb_exec:package install`) | 2 OPENs plus streaming | the extra one is avoidable (§6 P4) |
| `adb install-multiple` with N splits | N+3 | N+2, sequential | — | `client/adb_install.cpp:563-667` |
| `adb wait-for-device` | 2 | 0 | — | the server polls every 100 ms (`services.cpp:210-258`) |

### 4.2 Fixed costs stock pays on every call
1. Starting the process and the strcmp dispatch. [M] The exec floor is 1.67 ms, and stock spends ≈11 ms before its first request (`docs/research/call-latency.md`, run 012204).
2. A `host:version` connection with `ReadOrderlyShutdown` — `client/adb_client.cpp:286-298`.
3. A `features` connection — `client/adb_client.cpp:429-445`.
4. A stdin thread, even when stdin is not a tty — `client/commandline.cpp:690-692`.
5. On the device, a fork+exec of `sh` on adbd's looper for every shell or exec call — `daemon/shell_service.cpp:296-331,403-410`.
6. Waiting for EOF after the exit packet — `client/commandline.cpp:305-322`.

### 4.3 Throughput ceilings and why
- Each stream has one ≤1 MiB WRTE in flight unless the server was started with `ADB_BURST_MODE=1` — `sockets.cpp:240-253` and `transport.cpp:1299-1302`.
- Sync, however, moves 64 KiB `DATA` records inside that stream — `file_sync_protocol.h:146`.
  - [E] The local socket reads up to 1 MiB per event (`sockets.cpp:183-212`), so on push several sync records share one WRTE.
- The host USB backends keep one synchronous transfer in flight per direction — `client/usb_linux.cpp:72-82` and `client/adbusb/adb_usb_connection.cpp:21-77`.
- On the device, sync allocates a Block per chunk, writes with no fsync and decodes on one thread — `daemon/file_sync_service.cpp:306-346`.
- [C] AOSP's Pixel 8 USB figures: sink 128, source 234, push 143, pull 190 MiB/s (`docs/dev/internals.md:117-124`). Burst mode raised a USB-3 push from ≈202 to ≈341 MB/s (`docs/dev/delayed_ack.md:84-108`).
  - [E] The sink/source vs push/pull gap is the device filesystem plus the sync loop. Burst mode removes the stop-and-wait gap between WRTE and OKAY.
- [M] This repo's emulator push runs at ≈500 MB/s (PLAN §1). The link is loopback TCP, so the window and the device matter more than the wire.

---

## 5. Follow adb: what to copy exactly and what to improve

### 5.1 Copy exactly (compatibility surface)
These are observable to the user or to adbd, so adb2 must match them byte for byte:
- **Smart-socket framing and replies:**
  - `%04x` lengths, `OKAY` / `FAIL%04x<msg>`, the 8-byte LE TransportId after `tport` — `client/adb_client.cpp:118-153` and `adb.cpp:1342-1359`.
  - forward/reverse's **second** status — `adb.cpp:1147-1154`.
  - `host:version` = `0029` — `adb.cpp:1497-1499`.
- **Server selection inputs:** `-L/-H/-P`, `ADB_SERVER_SOCKET`, `ANDROID_ADB_SERVER_ADDRESS`, `ANDROID_ADB_SERVER_PORT`, `ANDROID_SERIAL` (not suppressed by `-t`), and the `-s` glue rule — `client/commandline.cpp:1592-1707`.
- **Shell semantics:**
  - Unescaped space-joined args — `client/commandline.cpp:794-798`.
  - Exit 255 when there is no exit packet; 128+SIGPIPE on write failure — `client/commandline.cpp:297-323`.
  - `exec-out` always exits 0 — `client/commandline.cpp:1835`.
  - The env adbd sets (only relevant if adb2 runs commands itself, as in #56's stub pool) — `daemon/shell_service.cpp:254-281`.
  - The PTY-in-raw-mode semantics of `exec:` (controlling tty, SIGHUP on close) — `daemon/shell_service.cpp:832-847`.
- **Sync semantics:**
  - adbd creates parent dirs implicitly — `daemon/file_sync_service.cpp:361-372`.
  - Mode bits are copied user→group/other — `daemon/file_sync_service.cpp:533-535`.
  - mtime is in seconds — `daemon/file_sync_service.cpp:552-557`.
  - The `--sync` skip rule is size **and** mtime for directories but mtime only for a single file — `client/file_sync_client.cpp:1052-1060,1408-1423`.
  - Compression defaults: push Any, pull None — `client/commandline.cpp:2022,2036`.
- **Feature gating:** use a feature only if both sides list it (`transport.cpp:1329-1331`). Treat `libusb` and `push_sync` as host-only (`adb.cpp:1447-1456`).
- **`A_OPEN.arg1`:** it must be 0 unless the transport negotiated delayed_ack, or adbd closes the stream — `adb.cpp:504-511`. This matters only for `Transport::Direct` (M9).
- **The kill/restart dance on a version mismatch** — `client/adb_client.cpp:330-333`. adb2 must keep deferring to stock for it (ADR-0002).

### 5.2 Legal improvements: same wire, different behaviour
Each item below changes only what adb2 does as a client, or how it starts the stock server. Nothing new goes on the wire.
- **Skip the redundant per-process probes.** `host:version` and `features` come from server memory (`adb.cpp:1434-1445,1497-1500`). Cache them per (server, transport id), or skip them when a `tport` reply already proves the server speaks the protocol. This is already measured in agent-cold-start.md (`tportcache_hit` 1.6–1.8 ms vs 19.3 ms stock) [M].
- **Do not start a stdin pump the call does not need.** Stock always starts one (`client/commandline.cpp:690-692`). For a non-interactive call with stdin at EOF, a client can send `kIdCloseStdin` (`shell_protocol.h:51`) and skip the thread. This is observable only through stdin consumption, which the differential suite must cover.
- **Pipeline pull [E, needs a probe].** adbd's sync loop is serial but reads back-to-back requests (`daemon/file_sync_service.cpp:862-866`), so a client can queue several `RECV`/`LIST`/`STAT` requests and read the replies in order. Stock does not (`client/file_sync_client.cpp:1641-1664`).
- **Parallel sync streams.** Every `sync:` gets its own adbd thread (`daemon/services.cpp:401-402`). Without burst mode each stream is stop-and-wait. [E] So N parallel sync connections keep N WRTEs in flight, which partly recovers what burst mode gives.
- **Opt-in burst mode.** When adb2 is the one starting the server, it can export `ADB_BURST_MODE=1`: a flag Google ships, with a 32 MiB window (`transport.cpp:1251-1305`, `adb.h:39`). `server-status` tells adb2 whether a running server has it (`adb.cpp:1389`).
- **Install without the speculative probe.** If no `.idsig` exists locally, incremental cannot succeed (`client/incremental.cpp:118-152`), so the `settings get` round trip (`client/adb_install.cpp:388-407`) changes nothing and can be skipped. `install-write` streams for splits can run in parallel if PackageInstaller sessions accept them [E, needs a probe].
- **Event-driven waits.** `track-devices` pushes state changes (`transport.cpp:670-785`). A wait built on it notices a change at once, where `wait-for-*`'s server poll can be up to 100 ms late (`services.cpp:251-257`).
- **Real exit codes for framework commands.** `abb:` always reports 1 (§3.4). A helper that needs a status must parse the output, or use `shell,v2:cmd …`. The resident agent can run `cmd` itself and report the real code.
- **Raw frames for screenshots.** Raw `screencap` (no `-p`) skips the device's PNG encoder, which takes ≈550 ms of the 595 ms (PLAN §1) [M].
  - Carry the pixels over `shell,v2` (a socketpair), not `exec:` (a PTY, see P11) and not `framebuffer:`.
  - `framebuffer:` relays in 640-byte pieces (`daemon/framebuffer_service.cpp:172-187`).
  - #74 measured this route [M]: 128.7 vs 649.5 ms on the home scene, pixel-identical.

---

## 6. Proposals, ranked by impact [E unless an [M] run is cited]

| # | Proposal | Why (source) | Expected win | Ticket |
|---|---|---|---|---|
| P1 | Keep fork off adbd's looper: resident agent on `localabstract:` (one `connect()`, no fork) | fork+exec blocks the looper (`daemon/shell_service.cpp:403-410`); `localabstract:` is a synchronous connect (`socket_spec.cpp:336-358`) | [M] 3.8 vs 18.9 ms on the emulator (agent-cold-start.md) | #56 / #59 (these overlap; see the note below) |
| P2 | Host daemon plus a cache of `version`/`features`/`ro.*` keyed by transport id | each is a new TCP connection answered from server memory (`adb.cpp:1434-1445,1497-1500`) | [M] 1.6–2.4 ms vs ~19 ms | #60 |
| P3 | `abb_exec` for `pm`/`cmd`/`settings` in helpers and JSON mode; never for plain `shell` | resident `abb`, no `sh` (`daemon/abb.cpp:72-113`); `abb:` exit code is always 1 (§3.4) | [M] 4.65× on `pm list packages` | #57 (root cause added as a comment) |
| P4 | Native `install` / `install-multiple`: skip the incremental probe when there is no `.idsig`; probe parallel `install-write` | `client/adb_install.cpp:388-407,563-667` | one device round trip per install, plus (N−1)·write time for splits [E] | #69 (added as a comment) |
| P5 | Opt-in burst mode for servers that adb2 starts, plus a `server-status` check and a push/pull benchmark | host-only gate (`transport.cpp:1299-1302`); [C] 202→341 MB/s | up to ~1.7× bulk on USB 3 [C], unmeasured here | #80 (new) |
| P6 | Pull and LIST pipelining, plus N parallel `sync:` streams for many-file push/pull | serial RECV (`client/file_sync_client.cpp:1641-1664`); one thread per sync (`daemon/services.cpp:401-402`) | many-file pull, class F [E] | #41 (added as a comment) |
| P7 | Waits built on `track-devices` and device-side polling, not `wait-for-*` | 100 ms server poll (`services.cpp:251-257`) | ≤100 ms per wait, no extra processes | #35 (added as a comment) |
| P8 | Raw-frame screenshot over `shell,v2` with a fast encode (not `exec:`, not `framebuffer:`) | PNG encoding dominates; `exec:` is a PTY; `framebuffer:` relays 640 B at a time | [M] #74: 128.7 vs 649.5 ms on the home scene | #74 (added as a comment), parent #36 |
| P9 | Fleet mode on one tokio runtime, not N CLI processes | the server's looper dispatches one fd per wakeup (`fdevent/fdevent.cpp:152-162`) and linear socket lookups (`sockets.cpp:48-77`) | scaling, not latency | #42 (multi-device fan-out); M7 in PLAN §8 |
| P10 | `Transport::Direct` over USB with several URBs in flight | the host has 1 synchronous transfer per direction (`client/usb_linux.cpp:72-82`) while the device has 8×16 KiB (`daemon/usb.cpp:62-66`) | bulk throughput toward link speed [E] | M9, phase 5. Deliberately not ticketed: PLAN §6 makes it optional and last, and #80 measures the cheaper lever first |
| P11 | Bulk device→host reads go through `shell,v2` (a socketpair), not `exec:` (a PTY) | `exec:` is a PTY in raw mode (`daemon/shell_service.cpp:832-847`); v2 raw uses socketpairs (`daemon/shell_service.cpp:296-328`). [E] PTY master reads return small chunks, and each chunk becomes one stop-and-wait WRTE (`sockets.cpp:183-253`). | explains #75's ~3.5× [E, needs a strace/packet-size probe] | #75 (added as a comment) |

**Note on #56 and #59.** Both describe the resident agent on `localabstract:`. #56 phrases it as "adbd's main loop is not blocked". The source is more exact: adbd does a synchronous `connect()` on its looper (`services.cpp:83-95`, `socket_spec.cpp:336-358`). That is no fork and microseconds when the agent is accepting [E], but a full listen backlog would stall it.

---

## 7. Corrections to earlier notes and to AOSP's own docs

### 7.1 `docs/research/adb-protocol.md` (fixed in this PR)
- The source revision was `main` @ 2025-03. It is now `android-17.0.0_r2` with line citations.
- The header field is `data_check`, a byte sum that is zeroed at version ≥ 0x01000001 and never verified on receive. It is not `data_crc32`.
- `exec:` gets a PTY in raw mode, not a pipe. `abb_exec:` goes through a socketpair to the `abb` process, not a PTY.
- `SEND` v1 carries no `OKAY` per chunk; that part was right. What it missed: small files (< 64 KiB) always use v1, uncompressed, packed into one write, and sync mode stays open until `QUIT`.
- `delayed_ack` is advertised by adbd always, and by the host only with `ADB_BURST_MODE=1`. The window is 32 MiB, and `A_OPEN.arg1` / `A_OKAY` change shape when it is on.
- `auto_setup_adb_over_wifi` is added only behind an aconfig flag on API ≥ 38 (`transport.cpp:1292-1298`). That explains why our Android 17 emulator did not advertise it.
- `libusb` and `push_sync` are host-features only.
- The "Why one `adb shell X` costs tens of ms" section is updated: `features` is answered from server memory with no device round trip, the client waits for EOF after the version reply, and the device-side fork blocks adbd's looper.

### 7.2 AOSP `docs/dev/*.md` vs source

The prose docs are partly stale, so the source wins. The rows come from the audit pass, which cited source lines for each. I re-read about ten rows by hand: protocol.md:65, the delayed_ack trace, sync.md, internals.md:90, STLS, `local:`, track-app, unknown commands, the watchdog, root.md. Doc paths are `docs/dev/<file>:<line>`.

| Doc:line | The doc says | The source does | Cite |
|---|---|---|---|
| `docs/dev/protocol.md:40-43` | Corrupt payload or unknown command MUST close the connection | Unknown commands are logged and dropped. The payload check is never verified on receive. | `adb.cpp:627-629`, `transport.cpp:1779-1793` |
| `docs/dev/protocol.md:65` | version=0x01000000, maxdata=256 KiB | A_VERSION 0x01000001 (skip checksum), MAX_PAYLOAD 1 MiB | `adb.h:34-59` |
| `docs/dev/protocol.md:74-75` | Unknown version or too-small maxdata → close | No rejection: both sides take the minimum of version and payload | `transport.cpp:1233-1236` |
| `docs/dev/protocol.md:77-80` | Identity `<systemtype>:<serialno>:<banner>` | `"%s::%s"` with an empty serial, then `;`-separated props and `features=` | `adb.cpp:294-316` |
| `docs/dev/protocol.md:82-88` | `STLS(type, version, "")` | `arg0 = A_STLS_VERSION`, `arg1 = 0` | `adb.cpp:319-324` |
| `docs/dev/protocol.md:111,136,155-170` | OPEN arg1 = 0; READY has no payload; one WRITE until READY | With delayed_ack: OPEN arg1 = 32 MiB window, OKAY carries an int32 credit, many WRITEs in flight | `sockets.cpp:600-603`, `adb.cpp:504-511,538-579` |
| `docs/dev/protocol.md:124-133` | Destinations `udp:`, `local-dgram:`, `local-stream:`, `shell`, `upload`, `fs-bridge` | None of these exist. Real ones are `tcp:`, `vsock:`, `local*:`, `shell…:`, `sync:` and so on. | `socket_spec.cpp:70-80`, `daemon/services.cpp:284-410` |
| `docs/dev/protocol.md:146-148` | READY for an unknown stream is ignored | The receiver answers `CLSE` | `adb.cpp:583-590` |
| `docs/dev/overview.md:23-25` | States OFFLINE/BOOTLOADER/RECOVERY/ONLINE | 12 states, from connecting through rescue; "online" is shown as `device` | `adb.h:106-124`, `adb.cpp:144-173` |
| `docs/dev/overview.md:107-109` | After OKAY the connection stays open for more requests | After a handled host request the smart socket is closed. Only a transport switch keeps it open. | `sockets.cpp:887-898` |
| `docs/dev/internals.md:90` | "amessage arg1 and arg2"; "an apacket is sent only after the previous one has been confirmed" | The fields are arg0/arg1. With delayed_ack, many are in flight. | `types.h:148-155`, `sockets.cpp:240-253` |
| `docs/dev/delayed_ack.md:40,69` | `A_OPEN(arg1=1MiB)`; OKAY acks "the last received A_WRTE" | The window is 32 MiB. OKAY credits the bytes flushed to the local fd, and the credit can be negative. | `adb.h:37-39`, `sockets.cpp:142-164` |
| `docs/dev/sync.md:24` | "Sync mode is implicitly exited after each sync request" | The service loops until `QUIT` or an error | `daemon/file_sync_service.cpp:803-868` |
| `docs/dev/sync.md:28-81` | Only v1 (LIST/RECV/SEND/STAT) | v2 also exists: STA2, LST2, LIS2/DNT2, SND2/RCV2 with compression and dry-run flags, plus QUIT | `file_sync_protocol.h:23-146` |
| `docs/dev/asocket.md:73-77` | Back-pressure at a MAX_PAYLOAD queue threshold | Legacy: OKAY only when the queue is fully drained. Delayed-ack: OKAY(bytes) after any progress. | `sockets.cpp:142-164` |
| `docs/dev/asocket.md:146-148,201-203` | The smart socket creates the remote socket when it sends OPEN | The remote socket is created when the first A_OKAY arrives | `sockets.cpp:952-964`, `adb.cpp:571-575` |
| `docs/dev/services.md:44-60` | Lists `transport*` variants only | Also `host:tport:` (returns an 8-byte id), `host-transport-id:`, `features`, `host-features`, `connect`/`disconnect`/`pair`, `reconnect*`, `attach`/`detach`, `wait-for-*` | `adb.cpp:1302-1615`, `services.cpp:268-302`, `sockets.cpp:853-877` |
| `docs/dev/services.md:55-58` | `transport-local` = one emulator | It also covers `adb connect` TCP devices | `transport.cpp:1578-1590` |
| `docs/dev/services.md:171-176` | `shell:` args must be space-separated and cannot contain `"` | adbd runs `sh -c <cmd>` verbatim, so normal sh quoting applies | `daemon/shell_service.cpp:387-392` |
| `docs/dev/services.md:193-196` | `abb:` is a "direct connection to Binder"; example uses the character `0` as separator | Output is framed with shell protocol v2. The separator is a NUL byte. Exit is always 1 (§3.4). | `daemon/abb.cpp:51-113`, `adb.h:206` |
| `docs/dev/services.md:198-200` | `abb_exec:` uses a raw PTY | A socketpair from the in-process command, with stderr dup'd into stdout | `daemon/shell_service.cpp:421-446` |
| `docs/dev/services.md:229-232` | `tcp:<port>:<server-name>` reaches a remote host | The form is `tcp:<host>:<port>`, and adbd refuses any non-localhost host | `socket_spec.cpp:81-117,228-253` |
| `docs/dev/services.md:234-235` | `local:<path>` is a filesystem socket | On adbd `local:` means the RESERVED namespace (`/dev/socket/`) | `socket_spec.cpp:70-80` |
| `docs/dev/services.md:243-263` | framebuffer: 16-byte header, depth 16, one byte from the client per snapshot | A 56-byte v2 header (14×u32: red, blue, green, alpha offsets), bpp 16/24/32. Single shot. | `daemon/framebuffer_service.cpp:42-58,60-187` |
| `docs/dev/services.md:269,279` | track-jdwp is periodic; there is no one-shot variant | Sent on change only. A one-shot `jdwp` exists. | `daemon/jdwp_service.cpp:378-479`, `daemon/services.cpp:285-286` |
| `docs/dev/services.md:281` | `track-app:` | It is an exact match on `track-app`, with no colon | `daemon/services.cpp:289` |
| `docs/dev/services.md` (absent) | No `sink:`/`source:`, `reboot:`, `root:`/`unroot:`, `tcpip:`, `usb:`, `backup:`/`restore:`, `*-verity:`, `spin`, `reconnect`, `dev-raw:` semantics | All exist | `daemon/services.cpp:236-410` |
| `docs/dev/root.md:21-22` | adbd stays root only with `service.adb.root=1` | When `ro.secure=0` it stays root unless `service.adb.root=0`; `=1` only works on debuggable builds | `daemon/main.cpp:80-98` |
| `docs/dev/watchdog.md:5-6` | It "reboots the device" | It runs `reboot bootloader` | `daemon/watchdog.cpp:48-51` |
| `docs/dev/zero_length_packet.md:215-217,254-270` | The device disconnects on merged packets ("received too many bytes …") | The device reassembles packets with `APacketReader`, and those log strings no longer exist | `daemon/usb.cpp:564-569`, `apacket_reader.cpp:33-112` |
| `docs/dev/zero_length_packet.md:11-12` | Lists Linux/Windows/Mac/libusb backends | libadbusb, the default on macOS and Windows, is not mentioned. macOS sends an explicit ZLP; Windows uses `SHORT_PACKET_TERMINATE`. | `client/adbusb/macos.cpp:208-213`, `client/adbusb/windows.cpp:262-265`, `client/adbusb/adb_usb_connection.cpp:125-136` |
| `docs/dev/adb_usb_windows.md` (whole; links at :40,50,64,89) | WinUSB through AdbWinApi; links to `adb.md` and similar | The default is libadbusb, which calls WinUSB directly; AdbWinApi is used only with `ADB_USB_LEGACY=1`. The linked examples are `.txt` files under `adb_usb_windows_examples/`. | `client/adbusb/windows.cpp:62-78`, `client/adbusb/adb_usb_connection.cpp:125-136` |
| `docs/dev/adb_wifi.md:76-83,111-114`; `docs/dev/adbd_framework.md:39-46` | adbd publishes mDNS itself and starts mdnsd; IPC goes through `persist.adb.tls_server.enable` / `service.adb.tls.port` | On API ≥ 37 everything goes through `adbd_auth`. The mdnsd path is pre-37 only. adbd generates the instance GUID. | `daemon/mdns.cpp:58-108,143-160`, `daemon/adb_wifi.cpp:152-203`, `daemon/adb_wifi_pre37.cpp:31-68` |
| `docs/dev/adb_wifi_2.md:135` [E] | macOS `server-status` shows `usb_backend: NATIVE` | The macOS default is now libadbusb, which reports `LIBADBUSB` | `adb.cpp:1362-1371` |
| `docs/dev/incremental-install.md:86-103,115` | `pm install-incremental` / `pm incremental-install`; signature = "top merkle hash" | Sends `abb_exec:package install-incremental …`. The signature is base64 of the v4 signature bytes, followed by `:1`. | `client/incremental.cpp:87-94,124-172,272-285` |
| `docs/dev/adb_tradeinmode.md:35` [E] | `setprop service.adb.tradeinmode 1` | adbd reads only `persist.adb.tradeinmode` | `daemon/tradeinmode.cpp:30-45` |
| `docs/dev/overview.md:116`, `docs/dev/services.md:3`, `docs/dev/adb_wifi.md:62` | Point to OVERVIEW.TXT, SERVICES.TXT, `protocol.txt` | Dead links: the files are now `.md` under `docs/dev/` | — |

Confirmed **correct**:
- `services.md` says `exec:` uses a raw PTY. It does (`daemon/shell_service.cpp:832-847`).
- The `host:emulator:<port>` port semantics are right (`client/transport_emulator.cpp:78-82`).

### 7.3 Downstream notes in this repo to revisit
- **`docs/research/call-latency.md` and #56.** "≈27 ms per fork+exec" is a whole fork+exec+run measured through `sh`. The looper stall covers only fork until a successful exec (`daemon/shell_service.cpp:403-410`), so quote it as an upper bound.
- **#56.** It says adbd's "main loop is not blocked" on `localabstract:`. More exactly, adbd does no fork and one synchronous `connect()` on the looper (§6 note).
- **PLAN §1, item 3, and `adb-protocol.md` (old).** They said throughput is "not host CPU". That still holds, but the per-stream stop-and-wait window (§2.3) is a host-*protocol* limit that adb2 can lift legally (P5, P6).
