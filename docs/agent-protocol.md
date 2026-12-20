# adb2-agent wire protocol (v1, spike)

adb2 owns this protocol; nothing here comes from AOSP. The codec is `adb2_proto::agent`; the
examples below are the test vectors (`crates/adb2-proto/src/agent.rs`, tests `spec_*`).

Transport: the byte stream of `exec:/data/local/tmp/adb2-agent-<sha256-prefix>` (raw, no PTY: adbd
runs `sh -c <cmd>` with the socket as stdin/stdout). All integers are little endian.

## Frame

```
u32 len      bytes that follow (kind + id + payload); 5 <= len <= 16 MiB
u8  kind     request: op code; response: status
u32 id       chosen by the client, echoed in the response
..  payload  len - 5 bytes
```

Responses come back in request order (the agent is single-threaded); `id` lets a client check that.
A client may write any number of requests before reading (pipelining).

## Handshake

On start the agent writes one frame unprompted: `kind = 0x00` (HELLO), `id = 0`, payload
`u16 version` (= 1) then the ABI string (`aarch64-linux-android`). The client checks the version
before sending anything.

## Requests (`kind`)

| op | name | payload | OK response payload |
|---|---|---|---|
| 0x01 | ECHO | any bytes | the same bytes |
| 0x02 | GETPROP | property name (utf-8) | value bytes (empty if unset, like `getprop`) |
| 0x03 | GETPROP_MANY | `u16 n`, then n x (`u16 len`, name) | `u16 n`, then n x (`u16 len`, value) |
| 0x04 | EXEC | argv: each arg as `u16 len` + bytes, until payload ends | `i32 code` (-1 = killed by signal), `u32 stdout_len`, stdout bytes, then stderr bytes (the rest) |
| 0x05 | STAT | path (utf-8) | `u32 mode`, `u64 size`, `i64 mtime_sec` |
| 0x06 | READ_FILE | path (utf-8) | file bytes (error if larger than 1 MiB) |

## Responses (`kind` = status)

`0x00` OK with the payload above. `0x01` ERR with a utf-8 message. `0x02` BAD_REQUEST (unknown op or
malformed payload; message in payload). The agent keeps serving after ERR and BAD_REQUEST. A frame whose
`len` is out of range ends the session (the agent exits).

## Examples (hex)

ECHO "hi", id 1:
`07000000 01 01000000 6869`

OK response to it:
`07000000 00 01000000 6869`

GETPROP ro.build.id, id 7 (name is 11 bytes, `len` = 5 + 11 = 16):
`10000000 02 07000000 726f2e6275696c642e6964`

HELLO from an aarch64 agent (payload = `0100` + `aarch64-linux-android`, 21 bytes, `len` = 28):
`1c000000 00 00000000 0100 616172636836342d6c696e75782d616e64726f6964`

GETPROP_MANY ["a","bc"], id 2 (payload `0200 0100 61 0200 6263` = 11 bytes, `len` = 16):
`10000000 03 02000000 0200 0100 61 0200 6263`

ERR "x", id 3: `06000000 01 03000000 78`

EXEC ["true"], id 4 (payload `0400 74727565` = 6 bytes, `len` = 11):
`0b000000 04 04000000 0400 74727565`

EXEC response, code 0, stdout "ok", stderr "er" (payload 12 bytes):
`11000000 00 04000000 00000000 02000000 6f6b 6572`
