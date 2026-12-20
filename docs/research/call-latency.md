# Call latency: making every single adb call faster than stock (researched 2026-12-21)

The question (epic #43, ADR-0004 §3 and §6): native one-shot `shell true` takes 38.2 ms against stock's
55.7 ms on a USB 2.0 phone, only 1.5× [M: `bench/results/adb2-usb/20261220-210416`,
`bench/results/stock-adb-usb/20261220-210619`]. Passthrough to stock adds 1.5–2.4 ms (#28). Where
does the time go, and which routes make every call faster than stock, USB included?

**Sources.** AOSP `packages/modules/adb` at `android-17.0.0_r2`, fetched from
`https://android.googlesource.com/platform/packages/modules/adb/+/refs/tags/android-17.0.0_r2/<file>`.
Line numbers are at that tag.
**Probes.** `bench/probes/call-latency/`.
**Results.** `bench/results/call-latency/<ts>/`.
**Labels.** As in `docs/PLAN.md`: [M] measured (the result dir is given), [C] cited, [E] estimate.

> **Measurement runs.** The primary run is `bench/results/call-latency/20261221-012204`, taken on a
> quiet host: load1 was 3.98 at the start and 6.36 at the end. Every route was interleaved per
> iteration in the same process, and the stock CLI ran in the same rounds.
> - The second run of the session (`…/20261221-012347`) reproduces the route ratios. Its CLI block
>   drifted 41% (load rose to 8.6), so it is a drift-check failure and indicative only.
> - Two earlier runs under load1 17–60 (`…/20261221-011314` indicative, `…/20261221-004718`
>   INVALID) show the same ordering at 3–10× inflated absolute times.
> - Ratios quoted as "a / b" give run 012204 first and run 012347 second.
> - `…/20261221-012829-getprop` repeats the key routes with a real command (`getprop`, not the
>   builtin `true`). Its stock pair agrees within 0.7% (20.07 / 19.93 ms at load1 4.4), so it is the
>   cleanest CLI comparison in this note.
> - Sanity check: run 012204's stock `shell true` (18.40 ms) and adb2 `shell true` (7.14 ms) match the
>   saved baselines of 19.8 and 7.5 ms.

## 1. Where the time of one call goes

What happens, in order, when you run `adb2 -s X shell true` today:

| Step | Who | Crosses USB? | Cost [M, run 012204 unless noted] |
|---|---|---|---|
| exec + dyld of the CLI | host | no | 1.67 ms for an empty C `nop` (exec floor) |
| `host:version` (own connection) | adb server, answered from memory (`adb.cpp:1497-1500`) | **no** | 0.21 ms |
| `host-serial:X:features` (own connection) | server, from the cached `atransport` (`adb.cpp:1434-1445`) | **no** | 0.18 ms |
| `host:tport:serial:X` | server, a local switch (`adb.cpp:1302-1311`) | **no** | 0.17 ms |
| `shell,v2,raw:true` → A_OPEN | adbd **main thread**: `A_OPEN` (`adb.cpp:499`) → `create_local_service_socket` (`sockets.cpp:478-484`) → `ShellService` → `fork()`, then **block until `exec` succeeded** (`daemon/shell_service.cpp:309-331, 404-410`) | yes (OPEN, OKAY) | see below |
| `/system/bin/sh -c true` starts | device: exec, dynamic link, mksh init | — | emulator 2.4 ms; USB phone ≈ 27 ms (derived below) |
| exit packet, then close | adbd writes `kIdExit` last, then closes (`daemon/shell_service.cpp:788-797`) | yes (WRTE, CLSE) | about 1 USB round trip |

On the emulator, the whole `shell,v2:true` request (`s1`) takes 6.30 ms. An agent round trip that runs no process (`l0`) takes 2.14 ms. So **about 4.2 of the 6.3 ms is adbd creating the shell process**.

**On the USB phone, the device side is about 85% of adb2's call.**
- Measured [M: `bench/results/adb2-usb/20261220-210416`, `stock-adb-usb/20261220-210619`]:
  - adb2 `shell true` takes 38.2 ms, of which ≈4 ms is host work (emulator `adb2_shell_true` 7.1 ms minus the 2–3 ms device share), so ≈32–34 ms is link + device.
  - `d_shell_batch50` runs 50 `getprop` processes in one shell (sh forks, then execs each) in 1379 ms, ≈ (1379 − 38) / 50 ≈ **27 ms per fork+exec** on the phone. The emulator needs 2.4 ms for the same (PLAN §1).
  - `d_getprop` − `d_shell_true` is the cost of one extra exec, since mksh execs the last command of `-c` in place: 8.7 ms for stock, 12.3 ms for adb2.
- **The split is an estimate [E]:** on the phone, an exec is ≈9–12 ms, so a fork is ≈15 ms. That would make adbd's `shell true` ≈ fork 15 + exec sh 10 + link 2–3 ms.
  - A fork that dear is unusual. Samsung's kernel hardening is the plausible cause: RKP mediates page-table writes through the hypervisor, and DEFEX checks every `execve`.
  - `agentd bench` separates fork from exec on the phone in about a second (kill test 1).
- No host-side trick touches the device part. Only keeping process creation, above all a fork of adbd, off the critical path does.

Two more facts from the source shape every option below:
- **adbd's main loop is blocked during every shell spawn.** A_OPEN is handled synchronously, and `ForkAndExec` reads the child's error pipe until `exec` completes (`shell_service.cpp:404-410`). On the USB phone that is ~27 ms in which no other stream to that device progresses, so parallel shells to one device are serialized by it [C].
- **The device-side cost is exec, not fork** [M, `device_spawn.tsv`, timed inside the emulator]:

  | Route, timed inside the device | run 012204 | run 012347 |
  |---|---:|---:|
  | `fork()` + `_exit` (no exec) | 0.21 ms | 0.26 ms |
  | `posix_spawn("/system/bin/true")` (exec, no sh) | 2.65 ms | 3.39 ms |
  | `fork` + `execve(sh -c true)` (what adbd does) | 2.42 ms | 3.01 ms |
  | `posix_spawn(sh -c true)` (bionic vfork path) | 2.34 ms | 2.91 ms |
  | pre-spawned `sh`, `eval true` | **0.30 ms** | **0.40 ms** |

  vfork instead of fork barely matters. Avoiding the exec is **8.2× / 7.6×**.

## 2. Approaches

**Root.** None of the approaches below needs root. The agent runs as the shell uid that `adb shell` already has, abb is reached through adbd, and everything else is host-side.

Per-request medians are from `routes.tsv`: raw protocol, fresh connections, one complete call each, interleaved.

| Route | 012204 | 012347 |
|---|---:|---:|
| `s3` = version + features + tport + `shell,v2:true` (adb2 today) | 6.53 | 4.85 |
| `s1` = tport + `shell,v2:true` | 6.30 | 4.37 |
| `s1e` = s1, then wait for EOF after the exit packet | 5.98 | 4.53 |
| `x1` = `exec:true` | 5.64 | 4.43 |
| `v1` = `shell:true` (v1) | 5.81 | 4.28 |
| `l0` = tport + `localabstract:` agent, no process | **2.14** | **1.87** |
| `ls` = agent, posix_spawn `sh -c` | 5.80 | 4.69 |
| `lf` = agent, fork+exec `sh -c` | 6.09 | 4.60 |
| `lp` = agent, pre-spawned sh pool | **3.00** | **2.61** |
| `pmsh` = `shell,v2:pm list packages` | 18.93 | 13.60 |
| `abb` = `abb_exec:package\0list\0packages` | **4.07** | **3.19** |

Whole-process CLI timings (`cli.tsv`, run 012204, 60 runs each, process spawn included). These are indicative: the companion run's stock drifted 41%. For a CLI comparison with a valid stock pair, see the getprop run in §2.B.

| Command | median |
|---|---:|
| stock `shell true` | 18.40 |
| adb2 `shell true` today | 7.14 |
| minimal C client, `s3` route | 6.61 |
| minimal C client, `s1` route | 6.24 |
| minimal C client, pooled agent (`lp`) | **3.94** |
| minimal C client, `l0` | 3.59 |
| stock `shell pm list packages` | 34.32 |
| minimal C client, `abb` | **5.99** |

### A. Protocol: drop the redundant server round trips (host:version, features)

- **Mechanism.** `host:version` and `features` are answered from server memory and never touch the device (`adb.cpp:1434-1445, 1497-1500`).
  - Skip `features` by sending `shell,v2` directly. Modern adbd parses `shell[,args]:` (`daemon/services.cpp`, `ConsumePrefix(&name, "shell")`), and [E, not checked against old sources] pre-N adbd matched `shell:` exactly, so an old adbd fails the OPEN before running anything. A fallback to stock therefore stays pre-run (ADR-0004 §2).
  - Skip `version` by caching "server on port P answered 0029" for a short TTL, or by checking only after a failure.
- **Gain.**
  - [M] `ver` 0.21 + `feat` 0.18 ≈ **0.4 ms per call**. `s3` − `s1` is 0.23 / 0.48 ms.
  - The saving is the same on USB, since neither request crosses the link. That is ~1% of a USB call and ~6% of an emulator call.
- **Risks.**
  - A stale server of another version would no longer be killed and restarted as stock does (`client/adb_client.cpp:308-333`). Keep the check on the first call per TTL window.
  - The features gate is ADR-0002 §1, so skipping it needs an ADR note that an OPEN failure counts as "unsupported".
- **Cost.** Small.
- **Falsified side idea: pipelining.** Writing `host:tport:…` and the service request in **one** write loses the second request: on `SwitchedTransport` the server does `s->smart_socket_data.clear()` (`sockets.cpp:893-896`). [M] `pipelined_one_write.tsv` shows 3/3 calls hung until the 1 s timeout. Sending the service after the tport OKAY, as adb2 already does, is the only safe order.

### B. Device process model: a resident agent reached through `localabstract:` (no adbd fork)

- **Mechanism.** A small static daemon (`adb2-agent`, shell uid) listens on an abstract unix socket. The host opens `host:tport:X`, then `localabstract:adb2.<build-hash>`.
  - adbd serves that with `socket_spec_connect`: a plain `connect()`, no fork, and its main loop is never blocked (`services.cpp:86-93`).
  - scrcpy reaches its shell-uid server the same way [C, not re-checked in this session: Genymobile/scrcpy's server listens on `localabstract:scrcpy…` from a shell-uid app_process].
- **Three wins at once:**
  1. No adbd fork. [M] The bare agent round trip `l0` is **2.95× / 2.34×** cheaper than `s1`.
  2. The agent can run commands from a pre-spawned shell pool (approach C).
  3. **The cold-start problem of #24 goes away.** The build hash in the socket name *is* the version check. A connect FAIL means "not running, or another version". It costs one link round trip instead of the 130–150 ms `sha256sum`+`stat`+`id` measured on USB. It is also pre-run, since nothing executed, so falling back is allowed (ADR-0004 §2).
- **Gain [M].**
  - With `true`, a mksh **builtin**, `lp` (agent + pool) is **2.10× / 1.67×** faster than `s1` per request. The minimal client on that route takes 3.94 ms against stock's 18.40 (4.7×).
  - **With a real command the pool saves less**, because the pooled shell still has to exec the binary. In run 012829-getprop, `getprop ro.product.model` gives:

    | Route | median |
    |---|---:|
    | `s1` | 6.85 ms |
    | `lp` | 5.30 ms (**1.29×**) |
    | `ls` | 7.43 ms |
    | `l0` (no process) | 1.83 ms |

    Whole CLI: stock 20.07 / 19.93 ms, adb2 today 8.86, minimal C client via `lp` **6.62 (3.0× stock, 1.34× adb2)**.
  - The big lever for real commands is therefore **answering common ops in-process in the agent** (M1, already built in #24: `agent.getprop`), which costs about `l0`: 1.83 ms against `s1`'s 6.85 (**3.7×**). The pool covers the rest: builtins, scripts and pipelines, where it saves the sh exec.
  - Without the pool, spawning from the agent (`ls`/`lf`) is no faster than adbd on the emulator (5.80–6.09 against 6.30 ms), because exec dominates there. On the phone the fork may dominate instead (§1).
- **USB [E].** The link needs ≈2–3 ms: one round trip for OPEN/OKAY (no fork), and about one more for the command and its reply. The host adds ≈3–4 ms.

  | Command kind | Device cost | Total | vs stock | vs adb2 today |
  |---|---|---:|---:|---:|
  | builtin, or an op the agent answers in-process | ≈0.5–1 ms | **≈6–8 ms** | 7–9× (55.7) | 5–6× (38.2) |
  | real binary through the pool | adds one exec, ≈10 ms (§1) | ≈16–18 ms | ≈3.5× (`getprop` stock 64.4) | ≈2.8× (`getprop` adb2 50.5) |

  The pool still avoids adbd's fork, the estimated ≈15 ms on the phone. Kill test 1 (§4) turns these into [M].
- **Risks.**
  - **Exact `adb shell` semantics.** The agent must reproduce adbd's child:
    - environment: `HOME`, `HOSTNAME`, `LOGNAME`, `SHELL`, `TMPDIR=/data/local/tmp`, `USER`, `TERM` (`shell_service.cpp:253-281`);
    - `setsid`, `SIGPIPE` reset to default, `oom_score_adj` −950 (`:335-370`);
    - cwd `/`, stdout/stderr split, exit code;
    - SIGHUP to the child when the stream closes (`:581-588`);
    - stdin forwarding and the close-stdin packet.
  - **Security.** Only `SO_PEERCRED` uid 0 or 2000 is accepted. adbd runs as shell or root; apps cannot hold uid 2000. The probe enforces this.
  - **Lifetime.** [M] A `setsid … &` daemon survives the end of the `adb shell` that started it (`agentd_ps.txt`, PPID 1). A reboot kills it; `adb kill-server` does not.
  - **Compatibility.** ADR-0003 plain mode stays byte-identical. [M] `verify.txt`: for `echo out; echo err >&2; exit 7`, the stdout+stderr bytes and exit status 7 equal stock's on every agent route.
- **Cost.** Medium. `adb2-agent` exists already (#24). It needs a listener with a versioned name, a spawn path with adbd's environment, `adb2 agent up`, and an ADR-0004 route-table row.

### C. Device process model: pre-spawned shell pool (avoid the exec)

- **Mechanism.** The agent keeps K shells that are already exec'd, linked and initialized, blocked in `read`. A request writes the command, the shell `eval`s it, and the pool refills after the reply. Without the pool, the agent spawns `sh -c` with posix_spawn (bionic: vfork) from a small static process.
- **Gain.** [M] For a builtin, the device-side cost drops from 2.42 ms to **0.30 ms (8.2×)**, and end to end `lp` against `s1` is 2.10×. For a real binary the exec of that binary stays: `getprop` goes from 6.85 to 5.30 ms (1.29×). [E] On the USB phone the pool also keeps adbd's fork (≈15 ms est.) and the sh exec off the critical path.
- **Risks.**
  - `eval "$c"` in a running sh is not byte-identical to `sh -c "$c"` in corner cases: syntax-error message text, `$0`, and how stdin is wired.
  - **Plain mode needs a stub pool instead.** Pre-forked children of the small agent receive fds over `SCM_RIGHTS`, then `execve(sh -c cmd)` with adbd's exact argv and env. Semantics are identical, but the exec cost stays: `ls`, 5.80 against 6.30 ms on the emulator. It is still a big win on the phone if fork from a big process is the expensive part there (kill test 1 tells).
  - The eval pool is for JSON mode and helpers, where adb2 owns the contract (ADR-0003).
  - Every request costs one background spawn of device CPU. Bursts faster than the spawn time drain the pool, and requests fall back to a direct spawn, still without an adbd fork.
- **Cost.** Small on top of B.

### D. Android framework: `abb_exec` instead of sh → `pm` script → `cmd`

- **Mechanism.** `pm` is a shell script that runs `cmd package "$@"` ([M]: `cat /system/bin/pm` on the emulator), so `adb shell pm list packages` creates three processes: sh, sh and cmd. `abb` is spawned once by adbd and stays resident (`daemon/abb_service.cpp:76-79`). Each `abb_exec:` request is a binder call in a thread, with the stream fd handed back over `SCM_RIGHTS` (`daemon/abb.cpp:72-111`).
- **Gain.**
  - [M] `abb` against `pmsh`: **4.65× / 4.26×**. Whole process: 5.99 ms against stock's 34.32 ms (**5.7×**).
  - Output bytes are identical: sha256 `7be2a3c6…` for stock `adb shell pm list packages`, `pmsh` and `abb` (`verify.txt`).
  - USB [E]: at ≈27 ms per process, three processes are ≈80 ms, which matches stock's 73.6 ms. abb_exec should come out at **≈8–12 ms (6–9×)**.
- **Risks.**
  - **[M] On this Android 17 image, `abb:` (the shell-protocol variant) exits with status 1 for every command, successful ones included.** Stock's own `adb abb package list packages` also exits 1 (checked 2026-12-21, same emulator), so the bug is device-side. `shell pm …` returns 0, or 255 for a bad subcommand (`verify.txt`, `abb_exit_check.py`). `abb_exec:` carries no exit status at all.
  - So **plain-mode `adb shell pm …` cannot be routed to abb without changing exit codes.** Use abb_exec in helpers and JSON mode, and decide success from the output, as stock's own `adb install` does (`client/adb_install.cpp`). Plain mode keeps sh or the agent route.
  - abb_exec needs API ≥ 30 (feature `abb_exec`).
- **Cost.** Small. The work is result parsing per helper.

### E. Host process model: passthrough cost, CLI start-up, native host commands

- **Mechanism.** Passthrough is adb2's own exec and dyld, then its argument and env handling, then a second exec of stock.
- **Measured [M, `passthrough.tsv`, run 012204]:**

  | Command | median |
  |---|---:|
  | empty C `nop` | 1.67 ms |
  | stock `version` | 12.76 ms |
  | `adb2 version` (passthrough) | 15.25 ms (**+2.49 ms**) |
  | stock `get-state` | 13.35 ms |
  | `adb2 get-state` | 15.50 ms (**+2.15 ms**) |

  Isolated with a no-op target, `adb2_to_nop` − `env_nop` = 1.58 ms. That is about one bare `nop` exec (1.67 ms), so **adb2's own hop is already at the exec floor**. The other ≈0.5–0.9 ms of the +2.15–2.49 ms is unexplained (exec of a 20 MB universal binary from a parent that just exec'd? env growth from `ADB2_PASSTHROUGH_DEPTH`?). A `samply` profile is the next step.
  - Cheap trims that may help: resolve stock once and cache (PATH hash, path, dev/ino); dispatch on `argv[1]` before any env parsing.
- **What cannot be trimmed.** The exec floor. **ADR-0004 §3's "≤0.3 ms" is not reachable with exec passthrough** on macOS [M]: one extra process image costs ≈1.7 ms here. This is the measured ceiling and its cause, recorded for #28.
- **Making passthrough "free" means not passing through.** Stock spends ≈11 ms of start-up before its first request: `version` takes 12.76 ms against 1.67 ms for `nop` [M]. A host-only command done natively costs ≈ exec + one server round trip ≈ 2 ms [E], so it is ~6× *faster* than stock instead of 2 ms slower. Candidates:
  - `get-state`, `get-serialno`, `get-devpath`
  - `features`, `host-features`
  - `forward --list`, `reverse --list`
  - `wait-for-*`
  - `start-server` when the server is already up
  - `version`, printing stock's text cached by the stock binary's (dev, ino, mtime, size)
  - `devices`, which is already native

  Each needs a byte-diff against stock, including with the server down. Stock starts the server in that case, so adb2 must defer to stock (pre-run).
- **Persistent host daemon (adb2d) for one-shots?** It would save only the server connections (≈0.2 ms each) plus, with a pre-opened agent stream, one link round trip (≈1 ms on USB [E]). The CLI exec stays. It is worth having only after B, and only for the warm path (PLAN A'/B').
- **Cost.** Small per command.

### F. Caching and speculation: answer immutable queries without the device

- **Mechanism.** `getprop ro.*` values are immutable for a boot. Cache the raw output keyed by (server identity, serial, transport id). `host:tport` returns the transport id from server memory (0.17 ms [M]), and the id changes whenever the device reconnects or reboots. `NextTransportId()` is a counter starting at 1 per server process (`transport.cpp:292-295`).
- **Gain [E].** A cached `adb2 shell getprop ro.build.version.sdk` costs ≈2.2 ms on any transport, against 64.4 ms for stock on USB (`stock-adb-usb/20261220-210619`, `d_getprop`): **≈25×**.
- **Risks.**
  - Ids restart at 1 when the server restarts, so (serial, id) can repeat after a reflash. Key on the server instance too, or validate with a one-round-trip `localabstract` ping to the agent that returns `boot_id`.
  - Plain mode must stay identical, so only an allowlist of exact argv qualifies.
- **Cost.** Small, plus invalidation tests.

### G. Transport: fewer packets, earlier exit

- **Packets per `shell,v2` call:** OPEN →, ← OKAY (after fork+exec), ← WRTE (exit), → OKAY, ← CLSE, → CLSE. The command already rides inside OPEN, because the service name *is* the command, so there is nothing left to merge.
- **Early exit.** adbd writes the exit packet last (`shell_service.cpp:788-797`), so the client can exit on `kIdExit` without waiting for CLSE. [M] Emulator `s1` against `s1e`: 6.30 vs 5.98 ms and 4.37 vs 4.53 ms, which is noise. [E] On USB it saves the CLSE leg, ≤1 ms.
- **delayed_ack and burst** matter for bulk only. They stay off unless the host sets `ADB_BURST_MODE=1` (`transport.cpp:1252`) [C], so they do nothing for latency.
- **USB 2.0 floor.** A warm agent getprop is ≈1 ms per round trip on the phone [reported in the sprint brief from PR #29's runs; not re-measured here], so a call needing 2–3 link round trips spends ≈2–3 ms on the link. The link is not the problem; the ≈27 ms spawn is.
- **Cost.** Trivial.

### H. Kernel/OS: vfork, static linking, and the fork-cost hypothesis

- **Mechanism.** posix_spawn (vfork) from a small static process instead of fork from adbd.
- **Gain.** [M] On the emulator, posix_spawn sh takes 2.34 ms against 2.42 ms for fork+exec, so only 3%. exec plus dynamic linking dominates, and `sh` is dynamic.
- **USB [E].** If the phone's fork of a mid-size process like adbd is expensive (RKP: every page-table update goes through the hypervisor), spawning from a tiny agent wins most of the 27 ms even without the pool. `agentd bench` on the phone settles it.
- **Cost.** Zero beyond B; it is the default spawn path.

## 3. Ranked recommendation

| # | Approach | Expected gain, one-shot | Measured on the emulator (quiet run 012204; second run) | Risk | Cost |
|---|---|---|---|---|---|
| 1 | **B (+ M1 ops, + C pool): resident agent on `localabstract:adb2.<hash>`**. The name is the version check (no cold hash check); common ops are answered in-process; other commands run from a shell pool with no adbd fork (stub pool in plain mode, eval pool in JSON/helpers) | USB: builtins and agent ops 55.7 → ≈6–8 ms (**7–9× stock**); real binaries ≈3.5× stock [E] | `l0` (agent op floor) **3.7×** faster than `s1` with getprop; pooled real `getprop` **1.29×**, pooled builtin **2.10× / 1.67×**; whole CLI with real getprop 6.62 vs stock 20.07 (**3.0×**); #24's cold check goes from 130–150 ms to one round trip | medium: exact shell semantics, daemon lifetime | medium |
| 2 | **D: abb_exec for pm/cmd/settings/am/dumpsys in helpers and JSON mode** | USB `pm list`: 73.6 → ≈8–12 ms (6–9×) [E] | per request **4.65× / 4.26×**; whole CLI 5.99 vs stock 34.32 ms (**5.7×**), same bytes | low (plain mode excluded: `abb:` exit status is wrong [M]) | small |
| 3 | **E: native host-only commands** instead of passthrough | 12.8 → ≈2 ms (≈6×) [E: nop 1.67 + one server request 0.2] | passthrough today **+2.49 / +2.15 ms** [M]; exec floor 1.67 ms [M] | low | small per command |
| 4 | A: skip the version and features requests | −0.4 ms per call [M] | ver 0.21, feat 0.18 ms | low (ADR note) | small |
| 5 | F: cache for immutable queries | getprop ro.* ≈25× on USB [E] | — | medium (invalidation) | small |
| 6 | G: exit on `kIdExit` | ≤1 ms on USB [E] | noise on the emulator | low | trivial |
| — | tport + service in one write | — | **falsified**: hangs (`sockets.cpp:893-896`) | — | — |
| — | adb2d host daemon for one-shots | ≤1.2 ms [E] | — | — | not before #1 |

**Build first: #1.** It is the only lever on the ≈85% of a USB call spent on the device (adbd fork + exec). Its value comes in this order: in-process agent ops; no adbd fork; no cold hash check, which fixes #24's 225 ms cold start; then the pool for builtins and scripts. #2 and #3 are cheap and independent, so they can go in parallel.

**Stays on stock until proven:** plain `shell pm …` through abb (exit codes differ [M]). Passthrough itself cannot reach ≤0.3 ms (exec floor [M]); the answer there is more native host commands.

## 4. Kill tests (need the USB phone; the coordinator runs them)

1. **Agent route on USB.** Run `bench/probes/call-latency/run.sh` with `SERIAL=<phone> SERIAL_LABEL=usb-phone TRANSPORT="USB 2.0" PORT=<the phone server's port>`. It pushes and starts `cl_agentd`; stop it afterwards with `pkill -x cl_agentd` and delete it.
   - **Kill** if the `lp` median with `true` is > 15 ms, or < 2.5× faster than `s1` in the same run.
   - Then run `real_cmd.sh` with the same variables. **Kill the "real binaries" claim** if `lp` with `getprop` is < 1.5× faster than `s1` on USB; in-process agent ops (`l0`) then carry the case alone.
   - Read `device_spawn.tsv` too. If `fork+_exit` is ≫ 1 ms on the phone, fork cost is confirmed and the stub pool (plain mode) wins as well.
2. **abb on USB.** Same run, `abb` against `pmsh`. **Kill** if abb is < 3× faster.
3. **Native host commands.** A native `adb2 get-state` against stock. **Kill** if it is not ≥ 3× faster on a quiet host, or if any byte or exit code differs from stock: server up, server down, no device, unauthorized.

## 5. Probes and results

- `bench/probes/call-latency/host_probe.c`: raw smart-socket client, one mode per route, interleaved. `-v` verifies output bytes and exit status.
- `agentd.c`: the device daemon (`serve`) and the in-device spawn timer (`bench N`).
- `abb_exit_check.py`: exit codes of `abb:` against shell.
- `run.sh`: the whole session, with the stock baseline in the same rounds.
- `summarize.py`: pools the interleaved hyperfine rounds.
- `nop.c`: the exec floor.
- `real_cmd.sh`: the key routes with a real command, with two stock entries per round for the drift check.

Results in `bench/results/call-latency/`:

| Run | Host load1 | Status |
|---|---|---|
| `20261221-012204` | 3.98 → 6.36 | **primary** for routes, device spawn and passthrough (its companion's CLI drifted, so its CLI ratios are indicative) |
| `20261221-012829-getprop` | 4.39 → 4.36 | **primary** for the real-command CLI; stock pair within 0.7% |
| `20261221-012347` | 3.79 → 8.62 | routes agree; CLI drift 41%, so indicative (`NOTE.md`) |
| `20261221-011314` | 17.6 | indicative (`INDICATIVE.md`) |
| `20261221-004718` | ≈50–60 | INVALID for times (`INVALID.md`); its verification is valid |
