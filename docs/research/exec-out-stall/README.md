# exec-out stall (#124): diagnosis, phase 1

Tags: [M] measured here, [C] cited from AOSP android-17.0.0_r2 (local checkout, `packages_modules_adb/`), [E] estimate/inference.
Files here: `loop.sh` (the repro loop), `run-*.log` (summaries from the three runs).

## Evidence from the A32 hang (PR #123, `bench/results/perf-audit-a32/host-logs/hang-*`)
- [M] adb2 PID 139: `sample` shows one thread in `__recvfrom` (adb2 main thread, nothing else running); `lsof` shows fd 3 = TCP to the server on :5146, fd 1 -> `/dev/null` at offset 579,580. netstat: both ends ESTABLISHED, Recv-Q 0 / Send-Q 0 on both.
  So the client has nothing queued to read and the *server* has nothing queued to send. The client is not the one holding anything back.
- [M] Device: `head` (PPID adbd) `S` in `wait_woken`, fds 0/1/2 = `/dev/pts/0`. `wait_woken` in a PTY write means the PTY buffer is full and nobody reads the master side. After `kill 139` the device `head` was gone (PTY master closed -> SIGHUP).
- [E] Reading the two together: adbd stopped draining the PTY master and the host server stopped producing data, both with empty socket queues. That is a flow-control deadlock between adbd and the server (USB transport), not a client read loop that is "slow": a slow client would show a non-empty Recv-Q (data waiting) or non-empty server Send-Q.

## 1. Read loop comparison (code)
- [C] stock `copy_to_file` (`client/commandline.cpp:394-436`): `adb_read(fd, buf64K)` in a loop; `0` ends, `<0` ends with failure; `fwrite`+`fflush` to stdout. No timeout, no socket options besides TCP_NODELAY set by `socket_spec_connect`.
- [M] adb2 `ExecSession::copy` (`crates/adb2-core/src/transport.rs:523-575`): 64 KiB buffer, `read_timeout(None)` unless `--timeout`, `Interrupted` retried, `0` ends, other errors end, write errors ignored (`stop_on_write_error:false`), `set_nodelay(true)` at connect. Same shape. Differences found: none that can wait where stock would not.
  - EAGAIN: the socket is blocking and SO_RCVTIMEO is cleared, so there is no EAGAIN path; a spurious one would surface as `Err` and end the copy (not hang).
  - Short reads: handled (loop writes `buf[..n]`).
  - Close: stock exits the process (kernel closes fd); adb2 returns and the fd drops. Same.
  - The 5 s setup cap (`SETUP_TIMEOUT`) applies to the `host:tport:`/`exec:` handshake only; `copy` clears it. So adb2 and stock are both "wait forever" once the stream is open. [C]
- [C] Device: `exec:` (no shell protocol) runs in a PTY set to raw (`daemon/shell_service.cpp:836-846`), and the PTY master fd becomes an adbd local socket. adbd reads it only while its send window is open: `sockets.cpp:241-252` removes `FDE_READ` when `available_send_bytes <= 0` (delayed ack) or after every packet (legacy 1:1 ack) and re-adds it on `A_OKAY` (`sockets.cpp:441-459`). The server only sends `A_OKAY` after it flushed bytes to the client socket (`sockets.cpp:143-165`, "if no bytes were flushed, the window did not change and there is no need to send A_OKAY"). A lost or never-sent ack therefore leaves exactly the observed state: PTY full, `head` in `wait_woken`, both queues empty.

## 2. Reproduction attempts (emulator, read-only AVD `Pixel_10_b`, private server :5130, TCP transport)
Loop: `loop.sh` = `exec-out 'head -c 16777216 /dev/zero'` to a file, 60 s external watchdog, byte-count check, on hang capture `sample` + `netstat`/`lsof` + device `ps`/wchan/fds. Release builds of adb2 (this worktree, e8dad2e) and stock adb 37.0.0-14910828, alternated in blocks of 50 (30 for slow reader).

| condition | adb2 runs | stock runs | hangs adb2 | hangs stock | short/failed |
|---|---|---|---|---|---|
| ambient load (other sessions, load1 8-15, no burners of mine) | 260 | 260 | 0 | 0 | 0 |
| 14 CPU burners (`perl alarm 1500`, mine, stopped by me) on 10 cores, load1 45-70, fast reader | 300 | 300 | 0 | 0 | 0 |
| same burners, slow reader (64 KiB then 20 ms sleep through a FIFO: backpressure on the client socket) | 90 | 90 | 0 | 0 | 0 |
| total | 650 | 650 | 0 | 0 | 0 |

Reference: the A32 saw 1 hang in 256 adb2 runs and 0 in 164 stock runs, then 0/120 on retry [M, issue #124]. [M] With 0/650 here, a rate as high as the A32's 1/256 is still compatible (expected 2.5 hangs in 650 at that rate; P(0) ~ 8%), so this is weak evidence, not proof of absence. It does not reproduce on the emulator.
Not tried: A32/USB (told not to touch it). USB is the only transport where the hang was seen; the emulator uses adbd over TCP (`local_transport`), a different transport and thread model. [E] The A32 or another USB phone is needed to go further.

## 3. Best-supported hypothesis [E]
adbd <-> server flow-control stall on the USB transport: a window-update `A_OKAY` was lost or never generated, adbd stopped reading the PTY, the PTY filled, `head` blocked. adb2 is a passive reader on the loopback socket in that state. Ranked:
1. Lost or not-sent A_OKAY on the USB path (server or adbd). Prediction: stock adb hangs too, at a similar low rate, on the same phone under the same host load; the rate depends on USB/host load, not on which client binary runs. Test: 1000+ alternating runs on the A32 (or any USB phone) with burners, as above. Cheap to run once a lease exists.
2. adb2-specific client behaviour (e.g. its connect-then-switch sequence leaves the server socket in a different state than stock's). Prediction: a hang only with adb2 even on USB. The code review found no difference in the stream phase; the setup sequence `host:tport:` then `exec:` is what stock does too (`commandline.cpp` adb_connect), so this ranks low. Falsified if stock also hangs.
3. Device-side adbd wedge (PTY or fdevent), independent of the host. Prediction: `adb shell` on a second connection still works (the issue's `ps` did work) but no data moves on that stream; a restart of adbd clears it. Not distinguishable from 1 without adbd logs.
Stock can hang the same way: yes in principle. [C] stock has no read timeout (`copy_to_file`, above) and the stall is below the client, so any client waits forever; [M] not shown empirically (0/164 stock runs on the A32 is not evidence against it at a 1/256 rate: P(0 in 164) ~ 53%).

## 4. Proposal for part 2 (default no-progress timeout)
The contract problem is real regardless of cause: once the stream is open, nothing bounds the wait (CLAUDE.md: "every wait has a timeout").
- Add an idle (no-progress) timeout for open streams (exec-out, shell, any raw copy): `set_read_timeout(idle)` on the stream socket, re-armed on every read; independent of the whole-run `--timeout` budget, which stays as is. On expiry close the socket (as the budget path does, `shutdown(Both)`), which sends SIGHUP to the device PTY child [M: the A32 `kill 139` run shows the device `head` exits when the client closes].
- JSON mode: default idle timeout (suggest 60 s, `--idle-timeout <s>` and `0` = off). Emit the existing typed timeout error (exit 30, `kind: "timeout"`), with the bytes received so far and a `phase: "stream"` / `idle_ms` field. Output already written stays written (NDJSON/raw is not rewound). Agent-facing, so a hung call becomes an error instead of a wedged agent.
- Plain mode: **choice for the founder.** Stock waits forever; a default idle timeout changes behaviour for legitimately silent streams (`exec-out 'sleep 120; echo x'`, `logcat` on a quiet device, `screenrecord`, `tail -f`). Options:
  A. (compatible, recommended) plain mode keeps stock behaviour: no default idle timeout; the idle timeout applies only when the user passes `--timeout`/`--idle-timeout` or `--json`. Hung calls stay possible for stock-style users, same as stock.
  B. plain mode gets a long default idle timeout (e.g. 600 s) that prints `adb2: timed out: no data for N s` and exits 124 (the existing plain timeout exit). Diverges from stock only for streams silent >N s; escape: `--idle-timeout 0`. A 10 min hang like the A32's would still be seen as a 10 min hang.
  Either way plain mode must not silently hand over to stock after a timeout that fired mid-stream (command may have run; existing `command_may_have_started` rule).
- Not a fix for the cause. If the A32 run confirms hypothesis 1, the stall is in adbd/server and the right deliverables are a bug report upstream plus adb2's bounded, typed failure. A device-side watchdog helper (adb2 agent) could also detect "PTY full, nobody reading" but that is out of scope here.

## 5. Open items
- Lease the A32 (or any USB phone) for a 1000-run alternating adb2/stock loop under burners with the same `loop.sh` to test hypothesis 1 vs 2. `SERIAL=<serial> ANDROID_ADB_SERVER_PORT=<p> loop.sh <label> <bin> <n> <outdir>`; `SLOW=1` for the slow reader.
