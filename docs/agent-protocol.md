# adb2-agent wire protocol (v2, spike)

adb2 owns this protocol; nothing here comes from AOSP. The codec is `adb2_proto::agent`; the
examples below are the test vectors (`crates/adb2-proto/src/agent.rs`, tests `spec_*`).
v2 replaced v1 (u16 lengths, buffered EXEC output): see "Changes from v1".

Transport: the byte stream of `exec:/data/local/tmp/adb2-agent-<sha256-prefix>` (adbd runs `sh -c <cmd>` with
the socket as stdin/stdout, on a PTY in raw mode: bytes are clean, `daemon/shell_service.cpp:841-846`; the
stream ends with the SIGHUP the PTY hangup sends). The resident agent below uses a different transport. All integers are little endian.

## Stream start

The agent writes the 4 bytes `A2AG` (hex `41324147`) and then the HELLO frame. A client that reads
anything else (a shell error such as `/system/bin/sh: ...: inaccessible or not found`, a wrong binary)
reports what it received instead of parsing it as a frame.

## Frame

```
u32 len      bytes that follow (kind + id + payload); 5 <= len <= 16 MiB
u8  kind     request: op code; response: status
u32 id       chosen by the client, echoed in every response frame for that request
..  payload  len - 5 bytes
```

Both sides refuse a `len` outside the range; the agent never sends a frame it would refuse to read (a
response that would not fit becomes an ERR). Responses come back in request order (the agent is
single-threaded). A client may write any number of requests before reading (pipelining).

Strings and counts inside payloads are `u32` length-prefixed; a length that runs past the payload, a
count larger than the bytes left, or trailing bytes make the payload malformed (BAD_REQUEST).

## HELLO

Right after the magic: `kind = 0x00`, `id = 0`, payload `u16 version` (= 2), `[u8; 32]` SHA-256 of the
executable the agent runs from, then the ABI string. The client must check the version and that the
hash is the one it deployed (this closes the gap between "file checked" and "file executed"). The
hash is of the running inode (`/proc/self/exe`), so it stays right when a later deploy replaces the file
under the same name. If the agent cannot hash itself it sends magic and one ERR frame (id 0, a message)
instead of HELLO and exits; a client reports that message, never a made-up hash. HELLO's hash is
self-reported: any program can print a HELLO with the expected hash. The client's fast path therefore
starts the content-addressed file and, on a second connection at the same time, checks the file
independently (`sha256sum`, mode 755, owner = the exec user); the session is used only after both agree,
otherwise the client takes the push-and-verify path, which replaces the file. The wait for the first bytes
is at most min(1.5 s, half of the time left), so a silent file never spends a request's deadline and the
redeploy still has time.

Threat model, stated plainly. The hash/mode/owner check and HELLO guard against stale, truncated, corrupt
or accidental files and against other users writing in the directory. They do **not** bind the process
that runs to the file that was hashed (the path can be swapped between the check and the start), so they
do **not** defend against code that already runs as the shell user on the device; such code could also
ptrace the agent, so no client-side check could help. When adbd runs as **root** (`id -u` is 0 or fails in the start command) the start command prints `ROOT` instead of running the file, and the
file check also reports uid 0: the device is then marked agent-unsupported for the process lifetime and
requests fall back to shell v2 with `fallback_reason` "agent not used: adbd runs as root", because a
file the shell user can plant would otherwise run with root rights. A device without `sha256sum` or
`stat` is unsupported the same way (the check could never pass).

## Requests (`kind`)

| op | name | payload | OK response payload |
|---|---|---|---|
| 0x01 | ECHO | any bytes | the same bytes |
| 0x02 | GETPROP | property name (utf-8) | value bytes (empty if unset, like `getprop`) |
| 0x03 | GETPROP_MANY | `u32 n`, then n x (`u32 len`, name) | `u32 n`, then n x (`u32 len`, value) |
| 0x04 | EXEC | argv: each arg as `u32 len` + bytes, until payload ends | streamed, see below |
| 0x05 | STAT | path (utf-8) | `u32 mode`, `u64 size`, `i64 mtime_sec` |
| 0x06 | READ_FILE | path (utf-8) | file bytes (error if larger than 1 MiB) |

## EXEC streaming

The child runs with stdin at /dev/null. Its output is relayed as it arrives, never buffered whole:
zero or more `0x10` STDOUT / `0x11` STDERR frames (payload <= 64 KiB of raw bytes, same `id`), then one
final frame: `0x00` OK with `i32 code` (128 + signal number when the child was killed by a signal, like a shell: 137 for SIGKILL), or `0x01` ERR if the program could not be
started (nothing ran). The agent blocks on the socket when the client is slow, which stops reading the
child, which fills its pipe: backpressure end to end. If the client goes away the child is killed.

## Responses (`kind` = status)

`0x00` OK, `0x01` ERR with a utf-8 message, `0x02` BAD_REQUEST (unknown op or malformed payload; message in
payload). The agent keeps serving after ERR and BAD_REQUEST. A frame whose `len` is out of range ends the
session (the agent exits).

## Examples (hex)

Stream start + HELLO from an aarch64 agent whose binary hashes to `ab` x32 (payload 2 + 32 + 21 = 55, `len` = 60):
`41324147` then `3c000000 00 00000000 0200 ab*32 616172636836342d6c696e75782d616e64726f6964`

ECHO "hi", id 1: `07000000 01 01000000 6869` ; its OK response: `07000000 00 01000000 6869`

GETPROP ro.build.id, id 7 (`len` = 5 + 11 = 16): `10000000 02 07000000 726f2e6275696c642e6964`

GETPROP_MANY payload for ["a","bc"]: `02000000 01000000 61 02000000 6263`

EXEC payload for ["true"]: `04000000 74727565`

EXEC output, id 4: STDOUT "ok" `07000000 10 04000000 6f6b`; STDERR "er" `07000000 11 04000000 6572`;
final, exit code 3: `09000000 00 04000000 03000000`

## Changes from v1

u16 -> u32 lengths and counts (a 65536-byte argument used to be truncated and ran as a different argv);
EXEC output streamed in chunks instead of one reply (an agent holding 900 MB of child output ran the device
out of memory); magic + SHA-256 in the stream start; the agent enforces the frame cap on what it sends.

## Resident agent (`adb2-agent --listen`, `localabstract:`)

A daemon the host starts once and later reaches with adbd's `localabstract:` service: adbd does a
`connect()`, no fork and no shell (`daemon/services.cpp`, `socket_spec.cpp`). Frames are the ones above
(ops, ids, streamed EXEC), with a MAC after every frame. `OP_SHUTDOWN = 0x07` (empty payload, OK, then the
daemon exits) exists only here. Codec: `adb2_proto::auth`; vectors in its tests come from python `hmac`
(`bench/probes/resident-agent/vectors.py`) and RFC 4231 cases 1 and 2.

### Start

`adb2-agent --listen <secret-file> [--ttl <secs>]` (also `ADB2_AGENT_TTL_SECS`; default 600 s idle).
It refuses to run as root, refuses a secret file that is not a regular file of its own uid with mode
0600 (no group/other bits) and exactly 32 bytes, hashes `/proc/self/exe`, binds
`@adb2-<first 12 hex of that hash>-<16 hex random>` **before** forking (a taken name fails where the
starter sees it), then `fork`, `setsid`, `fork`; the intermediate child exits and **the original process
`waitpid`s it** before printing one line and exiting 0:
`adb2-agent listening <name> <boot_id> <sha256 hex>`. The daemon ignores SIGHUP and points stdio at
/dev/null, so the `exec:` stream that started it ends. (Without the wait the starter can exit while its
child is still in its session and the PTY hangup kills the daemon; `docs/research/agent-cold-start.md`.)
The version is in the name: a new agent binary gets a new name and an old daemon is never reached by a
new client (it exits on its TTL).

### Handshake (per connection)

```
server -> "A2AL" u16 1 nonce_s[16]                                  22 bytes, sent on accept
client -> nonce_c[16] HMAC(secret, "adb2-c" nonce_s nonce_c)        48 bytes
server -> u16 n  hello[n]  HMAC(secret, "adb2-s" nonce_s nonce_c hello)
hello  =  u16 protocol version, [u8;32] sha256 of /proc/self/exe, u8 len + boot_id, u8 len + abi
```
Then every frame, both ways, is `frame ‖ HMAC(k_dir, u64le counter ‖ frame)` with
`k_c2s = HMAC(secret, "adb2-k1" nonce_s nonce_c)` and `k_s2c = HMAC(secret, "adb2-k2" ...)`; the counter is
implicit, per direction, from 0. Replay, reorder, drop, bit flips and a frame bounced back all fail the
tag; the session ends on the first failure. Integrity only, nothing is encrypted. The server answers
nothing to a bad proof (closes). Before the proof every message is fixed-size (the client caps the
server hello at 256 bytes), so an unauthenticated peer cannot make either side buffer more.
The agent serves only peers whose `SO_PEERCRED` uid is 0, 2000 (adbd as shell) or its own, with a read
timeout on the handshake, at most 16 connections and one thread per connection; open connections and
served requests count as activity for the TTL.

The host may append one ECHO, GETPROP or GETPROP_MANY frame to its hello (`Client::seal_early`): one round
trip less, and what a squatter on the name could read is a property name. EXEC, file ops and SHUTDOWN
cannot be sealed before the server's proof verified (the type has no channel until then).

### Host side

- Secret: 32 random bytes in `<state dir>/secret` (0600, created with `create_new` + `link`, so racing
  processes agree). State dir: `$ADB2_STATE_DIR`, else `$XDG_STATE_HOME/adb2`, else `~/.local/state/adb2`.
  Pushed to `/data/local/tmp/adb2-s-<sha256(secret)[..8]>/secret` (dir 0700, file 0600) over `shell,v2,raw`
  stdin under `umask 077`, never in argv: two hosts with different secrets never share a file.
- Record per device serial (`dev-<hash>.rec`): name, boot_id, sha256 of the executable, ABI triple, the host
  agent file's (size, mtime), device path and `inode mtime size` of the file as verified. The full file
  check (`deploy`: sha256, mode 755, owner) runs when the daemon is started, i.e. once per boot, and on any
  mismatch (a changed host binary, other hash or boot id in the authenticated hello) the record is a miss.
- Hit path: read the record, stat the host agent file, `localabstract:<name>` (no `host:version`, no
  other device service), handshake, compare hello with the record, frames. The device is selected by serial
  (`-s`); other selectors take the existing routes.
- Every failure before the first request is a typed miss with a `fallback_reason`: no record, no secret,
  no socket (`FAIL closed`), proof failed ("squatted or not ours"), version, mismatch, binary changed.
  A request that was sent is never replayed, except the early `GETPROP_MANY` of a one-shot hit: it is read-only, so when the daemon fails after it was sent the call falls back to the native path (ADR-0004 section 2). EXEC never rides the daemon: `serve` opens the exec agent for commands until a differential run against stock covers signals, environment, stdin and disconnect. A command the daemon runs does start with default signal dispositions, and when the client disconnects the command's process group gets SIGHUP, as adbd sends SIGHUP to its shell child (`shell_service.cpp:580-595` at android-17.0.0_r2); unlike adbd, which never sends SIGKILL and waits without limit, the daemon sends SIGKILL to the group 500 ms later so a command that ignores SIGHUP cannot keep a connection (and the idle TTL) alive.
- Root adbd: the start command prints `ROOT` and nothing runs (same rule as the exec agent); the
  daemon itself refuses euid 0.

### Threat model

As above, plus: an app can bind any abstract name (measured), so it can squat `@adb2-...`. It cannot learn
the secret (only MACs cross the wire), cannot be accepted by the client, and sees at most the property
names of an early GETPROP. The random 64 bits of the name and SELinux (`untrusted_app` cannot
`connectto` shell) are defence in depth; the MAC does not depend on either. Code that already runs as the shell uid can read the secret file and ptrace the
daemon: out of scope, as for the exec agent.

## UI helper (`android/ui-helper`, #73)

A Java `app_process` (`dev.adb2.ui.UiHelper`) serves the same authenticated session as the resident agent
(handshake and per-frame MAC above, implemented with `javax.crypto` in `Session.java`; both sides are pinned to the
vectors of `bench/probes/resident-agent/vectors.py`, Rust in `adb2-proto`, Java by `android/ui-helper/build.sh test`).
Differences: the abstract name is `adb2-ui-<16 hex of HMAC(secret, "adb2-ui-name")>` (no host record; a helper of an older jar
is found at the same name, and a client that proved the secret may release and replace it); the hello's hash is the jar's
SHA-256 (`/proc/self/exe` is `app_process`); its protocol version is 1. Ops (`adb2_proto::ui`): `0x20` dump (u32le idle_ms →
the XML), `0x21` release (disconnect UiAutomation, answer, exit unless a capture is in flight), `0x22` dump_file (u32le idle_ms, then the UTF-8 absolute path → OK: the helper wrote the dump to that path with the platform's dumper, as `uiautomator dump <path>` writes it, unless it refuses the target with `not_servable`: a last component that is a link or not a regular file, a parent resolving into /proc, /dev or /sys, checked again after the idle wait). The OK payload of `0x20` and `0x22` starts with `u32le slot_ttl_ms`, the helper's ui idle TTL (how long it keeps the slot after this reply), then the body (the XML, or nothing); a client reads the passthrough marker's expiry from it. ERR payload: `<code>\n<message>`, codes `already_registered`,
`no_root`, `not_idle`, `not_servable`. Peers other than uid 0, 2000 and its own are dropped silently; it refuses to run as root. The jar is built by
`android/ui-helper/build.sh` (stored zip, fixed timestamps, the dex only). The same script builds the capture library for arm64-v8a and x86_64 beside it, `crates/adb2-cli/assets/libadb2shot-<abi>.so` (16 KB segments), and compiles each library's SHA-256 into the dex; CI rebuilds and `cmp`s all three committed files.

The helper listens first and connects UiAutomation on the first `0x20`; an owner already holding the slot is answered `already_registered` (nothing is killed, the next request tries again). `0x21` disconnects UiAutomation, closes the listener, answers, and ends the process (while a capture is in flight it only disconnects and answers: the process stays until a later release or its TTL); the ui idle TTL (`--ttl`) only disconnects, and `--proc-ttl` ends the process. Errors outside the four codes above are `other` with the exception text. A client that sees EOF before the greeting or during the handshake from this name treats the helper as gone (exiting) and, when it is not the one that just started it, as no helper; the client that has just started the helper retries up to 40 times, and only then, on repeated EOFs, calls the name squatted (a failed proof also closes silently, so one EOF proves nothing). A close in place of the answer to `0x21` is not an answer: a helper already releasing for another client drops the connections it had accepted, and a dead transport looks the same. The client connects afresh: after such a close, no socket, a close before the greeting or a close during the handshake means the helper is gone (released); on first contact the same answers mean none was running (`released:false`); a greeting means one is alive and gets its own `0x21` (up to 3 tries, then an error). A cached `serve` session that was closed is not evidence of a concurrent release (the close can be old), so `ui.release` treats it as first contact and checks afresh: finding no helper then gives `released:false`; only a close seen on the release's own fresh connection counts as `released:true`. A failure that ends a `0x20` as `other` (after UiAutomation had connected) disconnects UiAutomation first, so the slot is free for a client that falls back to stock `uiautomator dump`.

Dump payload: `u32le idle_ms`, optionally followed by `u32le ttl_secs` (1..=86400), which sets the ui idle TTL from that request on. The ui clock moves only for ops `0x20..0x2f`; every op moves the process clock. A helper at its 16-connection limit writes the four bytes `A2BY` instead of the greeting and closes (the client holds back the first bytes until it can tell, so a marker split across reads is still read); the client reads that as "busy", never as a bad proof.

Capture (`adb2_proto::shot`, #169): `0x30` shot, empty payload → OK: the PNG of the default display, at most 16 MiB - 5 bytes. ERR codes: `unsupported` (this device or frame cannot be reproduced exactly), `too_large`, `capture_failed`, `no_library`, `bad_library`, `other`. It uses no UiAutomation, moves only the process clock, and while one is in flight a release leaves the process running. It does not wait for a running dump. A capture counts as in flight until its reply is written; a write that stalls (the client stops reading) is given up, with a 20 s limit on each wait, and the connection closed (measured on the API 37 emulator: 51 s from the client stopping to the process ending under releases). A capture that takes over 15 s is `capture_failed`, and captures are refused until it returns. Capture needs API 34: on API 30-33 the answer is `unsupported` at once, with no probe process (support is #187). A device where the token route fails for good is probed once per helper process, then answers `unsupported`. Only the probe's own verdict (a class, method or library that is not there, exit 3) is for good. A probe that hit its 8 s limit, ended any other way (rc 137: a memory kill and a crash cannot be told apart) or could not start is `capture_failed`, and is tried again no sooner than 60 s later; so is running out of memory while the token class loads, however the reflection wraps it. More than one physical display is `unsupported` for as long as there is more than one.

The capture library is a file of its own, so the jar stays small and a device gets the library only if it is asked for a capture. With the libraries inside the jar (857 KB more), a warm `ui dump` on an A04 spent 0.74 ms longer before connecting, a cost that followed the jar's size: the CLI then hashed the jar on each call. For a cold `ui dump` the data does not show that size is the cause: inconclusive with the jar present, +36.6 ms [+4.4, +60.4] (90%) with it missing, from one pair of jars that differ in more than size (`bench/results/ui-warm-diag`, `bench/results/ui-jarcost/20261222-122019`). The verdict for the smaller jar, cold `ui dump`, this helper against main's, 90% intervals [M]: emulator, 48 pairs, jar present -0.6 ms [-4.9, +3.8], jar missing +2.8 ms [-2.1, +8.3] (`bench/results/ui-jarcost/20261222-134624`); A04, 24 pairs, jar present +8.1 ms [-30.8, +44.7], jar missing +26.5 ms [-28.2, +76.3], so a slowdown of 20 ms is not excluded on the A04 in either case; with the jar missing the estimate itself is above 20 ms, and the rule agreed on #169 accepted it only because the interval includes 0 (`bench/results/ui-jarcost/20261222-135704`). The helper loads `libadb2shot-<first 12 hex of its SHA-256>.so` from its own 0700 directory (the one holding the secret). No such file: ERR `no_library`, message `<abi> <sha256>`. Before the first load it opens the file without following a link and requires a regular file of its own uid, not writable by group or others, with that SHA-256, in a directory that passes the same ownership test; a file that fails is `bad_library`, `<abi> <sha256> <reason>`, and is not loaded. Neither answer is remembered: a capture after a push works in the same process. An ABI or API level with no library is `unsupported`. The check is against a missing, cut, stale or damaged file and against other uids. It does not close the gap between hashing and loading (the linker opens the path again): a process of the shell uid, or root, could swap the file there, and such a process can already read the secret and ptrace the helper.

What the host must do (host/CLI phase; not wired yet): embed both libraries in the binary as it embeds the jar, with `build.rs` embedding the bytes it hashed (as `ui_jar_digest` does), so it needs no hashing at run time. On `no_library` or `bad_library`, take `(abi, sha256)` from `ShotError::wanted_library`; if its library for that ABI has that digest, push it to `<helper dir>/adb2_proto::shot::library_name(sha256)` the way `ui_helper` pushes the jar (write a `.part`, `chmod 444`, `mv` over), and ask once more; otherwise, or on a second such answer, take the `screencap` route. A plain `adb push` or `sync` is not enough: adbd copies the user's permission bits to group and others (`daemon/file_sync_service.cpp:533-535`, android-17.0.0_r2), so a 0644 file arrives as 0666 and is refused. A 0444 source would pass that test, but adbd creates the file under its final name and fills it there (`daemon/file_sync_service.cpp:361`), so a capture during the transfer gets `bad_library`: push under another name and rename.
