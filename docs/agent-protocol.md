# adb2-agent wire protocol (v2, spike)

adb2 owns this protocol; nothing here comes from AOSP. The codec is `adb2_proto::agent`; the
examples below are the test vectors (`crates/adb2-proto/src/agent.rs`, tests `spec_*`).
v2 replaced v1 (u16 lengths, buffered EXEC output): see "Changes from v1".

Transport: the byte stream of `exec:/data/local/tmp/adb2-agent-<sha256-prefix>` (raw, no PTY: adbd
runs `sh -c <cmd>` with the socket as stdin/stdout). All integers are little endian.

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
