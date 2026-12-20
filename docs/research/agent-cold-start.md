# Agent cold start: making the on-device agent pay off for one-shot CLI calls (researched 2026-12-21)

Refs #43. Question: a new `adb2` process that wants one answer from the on-device agent (`agent.getprop`)
pays 22 ms on the emulator and ~225 ms on a USB phone today, against ~20 / ~82 ms for stock
`adb shell getprop X` [M, brief]. What would make the agent the fastest route for one-shot calls, so that
helpers can use it from the CLI and not only inside `serve`?

Legend as in `docs/PLAN.md`: [M] measured here (result dir cited), [C] cited (source line), [E] estimate.
Probes: `bench/probes/agent-cold-start/` (C, NDK clang; nothing in the product crates changed).
Results: `bench/results/agent-cold-start/`.

## Where the cold path spends its time today

`AgentSession::open_with` (`crates/adb2-core/src/agent.rs`) does, per new process:

1. `exec:if [ "$(id -u)" = 0 ]; then echo ROOT; else exec /data/local/tmp/adb2-agent-<h>; fi`
   — adbd forks `sh` (`daemon/services.cpp:398` → `StartSubprocess(.., kRaw, kNone)` [C]; note that adbd
   turns raw + no-protocol into a **PTY in raw mode**, `daemon/shell_service.cpp:841-846` [C], so `exec:`
   has a controlling terminal, which matters for daemonizing below), `sh` forks
   `id`, then execs the 392 KB agent, which hashes its own executable before it says HELLO.
2. In parallel, a second `exec:` stream: `id -un; id -u; command -v ...; sha256sum <file>; stat ...` —
   five more process starts and a 392 KB hash on the device.
3. The session is used only when both agree; then one GETPROP round trip.

So a one-shot call costs at least two adbd forks plus ~7 child processes plus two SHA-256 passes over
the agent, all to answer something `getprop` answers with one fork. The fix space is: do not start
anything (resident agent), do not check anything per call (cache the verification), or do not ask the
device at all (host cache / host daemon).

## Measured: one property, new host process, emulator [M]

Same session, stock first in every round, 8 interleaved rounds × 10 runs, `hyperfine -N`, value checked
against stock `adb shell getprop` before timing (`verify.txt`), `adb2 agent getprop` checked to route
`via: agent`. Emulator `sdk_gphone64_arm64`, API 37 user build, SELinux enforcing, host M2 Pro, load1 < 5.
Two runs: A = `bench/results/agent-cold-start/emulator-20261221-012256`, B = `…/emulator-20261221-012328`
(stock agrees within 0.7 %). `hostcli` is a ~35 KB C client: it is a lower bound for an `adb2` process,
and `adb2 shell getprop` vs `exec_getprop` (7.8 vs 6.9 ms) shows Rust `adb2` is within ~1 ms of it.

| mechanism (what a new process does) | A ms | B ms | stock / x | native / x |
|---|---:|---:|---:|---:|
| `stock_shell_getprop`: `adb shell getprop X` | 18.92 | 19.05 | 1.00× | 0.41× |
| `adb2_shell_getprop`: native shell v2 (today's default route) | 7.77 | 7.61 | 2.43–2.50× | 1.00× |
| `adb2_agent_cold_today`: `adb2 agent getprop` (start + parallel file check) | 20.76 | 20.40 | 0.91–0.93× | 0.37× |
| `exec_getprop`: one `exec:getprop X` stream | 6.88 | 6.61 | 2.75–2.88× | 1.13× |
| `exec_tiny_binary`: `exec:` a 6 KB C getprop | 6.94 | 7.06 | 2.70–2.73× | 1.10× |
| `exec_real_agent_nocheck`: `exec:` the real 392 KB agent, HELLO, 1 GETPROP, no checks | 8.53 | 8.32 | 2.22–2.29× | 0.91× |
| **`resident_abstract`**: `localabstract:` to a resident agent, challenge auth, 1 GETPROP | **3.80** | **3.79** | **4.97–5.03×** | **2.0×** |
| `resident_abstract_noauth`: same, no auth (auth cost = the difference, ~0.5 ms) | 3.21 | 3.31 | 5.76–5.89× | 2.4× |
| `resident_tcp`: `tcp:47311` to a resident agent, challenge auth (TCP_NODELAY) | 4.05 | 4.10 | 4.65–4.67× | 1.9× |
| **`hostd_unix`**: unix socket to a host daemon holding one agent session | **2.43** | **2.43** | **7.78–7.85×** | **3.2×** |
| `miss_then_start`: abstract connect fails → `exec:agentd start` → reconnect + auth + GETPROP | 10.65 | 10.53 | 1.78–1.81× | **0.73×** (loses) |

"native / x" = `adb2_shell_getprop` (adb2's current default route, ADR-0004's real comparator) / mechanism,
from run A (B agrees within 3 %).

Host-only cache (approach 4), two gated runs `bench/results/agent-cold-start/tport-20261221-013021` and
`…/tport-20261221-013034`: stock 19.39 / 19.26 ms, `tportcache_hit` **1.78 / 1.61 ms (10.9–12.0×)**,
`tportcache_miss` 7.89 / 7.89 ms (2.4–2.5×).

Where today's cold path goes, `checkcost-20261221-013027` and `…-013037` (each command alone, new
process): `exec true` 5.35 / 5.09 ms, the `id -u` guard around an exec 8.87 / 8.40 ms, the `verified()`
check stream 18.81 / 16.76 ms, stock 21.14 / 18.89 ms.

Indicative runs kept with a NOTE (not used for claims): `emulator-loaded-tcp-nagle-…005830` (load1 ≈ 13; same
ordering; there `resident_tcp` was 50 ms because the probe wrote proof and answer as two small TCP writes
→ Nagle + delayed ACK; fixed with TCP_NODELAY), `emulator-indicative-load6-…012211` (load1 ≈ 6, stock drift).

What the numbers say:
- The cold path today is not slow because the agent is slow: exec'ing the real agent with no checks is
  8.5 ms. The check stream alone takes 16.8–18.8 ms and runs in parallel, so it is the critical path of
  today's 20.4–20.8 ms; the `id -u` guard adds ~3.4 ms to the start stream [M, checkcost].
- Any `exec:` costs ~6.5–7 ms on the emulator (adbd fork + `sh` + exec), whatever it runs. Only a
  path with no device fork beats `exec_getprop`; on USB that fork is the ~32–34 ms that dominates [M, brief].
- A resident agent reached through `localabstract:` costs one adbd `connect()` (no fork) plus ~1.5 round
  trips: 3.8 ms, 5× stock and 1.8× the best fork-based path.
- A host daemon removes the adb-server connect, the transport switch and the OPEN: 2.4 ms, 7.8× stock.
- The first call after boot/TTL (miss → start → retry) is 10.6 ms: 1.8× faster than stock but **0.73× of
  adb2's native route** (7.7 ms). It is also a lower bound: the probe starts a 14 KB stand-in; the real
  agent adds ~1.6 ms (`exec_real_agent_nocheck` − `exec_tiny_binary`) plus a once-per-boot file check
  (~17 ms, the check stream above, can run in parallel). Break-even vs native: the miss costs ~3–5 ms
  more, every hit saves ~3.9 ms, so the resident agent wins from the **second** call within the TTL.
  Hence the CLI rule in the recommendation: a one-shot uses the agent only if its socket is already up.

## Approaches

### 1. Resident agent on an abstract socket, reached with `localabstract:` (device process model + protocol)

**Mechanism.** The agent, once started by `exec:`, daemonizes (fork, `setsid`, fork, stdio to /dev/null,
SIGHUP ignored) and listens on `@adb2-<id>`; it exits after an idle TTL (10 min proposed). A CLI call
opens `localabstract:adb2-<id>` — adbd resolves it with `socket_spec_connect` (`services.cpp:86-88`,
`socket_spec.cpp:78` maps `localabstract` to `ANDROID_SOCKET_NAMESPACE_ABSTRACT`) [C]: a `connect()` in
adbd, no fork, no shell. SELinux allows it: `allow adbd appdomain:unix_stream_socket connectto;`
(`system/sepolicy private/adbd.te:129`, android-17.0.0_r2) and `shell` is in `appdomain` (device
`plat_sepolicy.cil`, `typeattributeset appdomain (... shell ...)`) [C]; measured working [M].

**Auth (probe protocol, `agentd.c`).** On accept the agent sends `nonce_s[16]`; the client sends
`nonce_c[16] ‖ HMAC-SHA256(secret, "C"‖nonce_s‖nonce_c)` together with its first request; the agent answers
`HMAC(secret, "S"‖nonce_s‖nonce_c)` and then serves. Both sides prove the 32-byte per-host secret, and a
recorded hello cannot be replayed. The secret is created by the host, kept 0600 on the host and pushed to a
0600 file under a 0700 `/data/local/tmp/<dir>`; the agent refuses a secret file that is group/other-readable
or not owned by its uid. Cost of auth: 0.5–0.6 ms [M] (the wait for `nonce_s` + 2 HMACs). It can drop to
~0 by replacing the server nonce with a client timestamp + a short replay cache in the agent [E].

**Gain.** Emulator 3.8 ms, 5.0× stock, 5.4× today's cold agent [M]. USB [E]: host ≈ 2 ms + OPEN + 1.5 round
trips at ~1–2 ms each, no device fork → ≈ 5–8 ms against stock ~82 ms and today's ~225 ms: ~10–16× stock.
Derivation: on the S24 `shell true` is 38.2 ms of which ~32–34 ms is device round trip + fork [M, brief],
and the resident path removes the fork entirely; the round-trip cost per adb packet exchange on USB is the
unknown that a phone run must pin down.

**Risks.**
- *Who can connect* (SELinux, defence in depth). Measured on the emulator with an installed app: from `untrusted_app` (an Activity,
  Java `LocalSocket`) and from `runas_app` (native, via `run-as`), `connect(@adb2-acs)` is **denied by
  SELinux** (`avc: denied { connectto } … tcontext=u:r:shell:s0 tclass=unix_stream_socket`), and
  `/proc/net/unix` is unreadable from `untrusted_app` (EACCES), so the name cannot be listed either [M,
  `security-lifecycle-*/security.txt`]. In the files checked (`private/untrusted_app_all.te`,
  `private/app_neverallows.te`, `private/domain.te`, `private/shell.te`, `public/shell.te`,
  `private/adbd.te` at android-17.0.0_r2, and plain `allow` rules in the device's `plat_sepolicy.cil`)
  no rule granting app domains `connectto` on `shell` was found; `untrusted_app_all.te:104` lets apps
  connect to `runas_app` only [C]. OEM policy varies and permissive/userdebug builds exist, so the design
  must hold without SELinux: that requires the per-frame MAC below, not only the handshake.
- *Squatting.* Any app can **bind** an abstract name (measured: bind OK from both app domains). An app
  that binds `@adb2-<id>` while our agent is down makes our start fail with EADDRINUSE, and adbd *can*
  connect to the app's socket (`adbd appdomain:connectto`). Result: the client gets no valid proof →
  denial of service, never a wrong answer; the secret is not exposed (only MACs cross the wire).
  **But** the probe pipelines its first request with its hello, before the agent has proved itself, so
  a squatter **reads that first request** (harmless for GETPROP, not for an EXEC argv). The product must
  pipeline only non-sensitive ops before the proof arrives, and send EXEC/file ops after it (+~0.5 ms,
  half a round trip on the emulator [E]). Second caveat: the probe handshake authenticates
  the two ends but does not protect the frames after it, so a squatter that could *also* reach the real
  agent could relay the handshake and then inject its own requests. On abstract sockets that needs both
  the squatted name and the real agent's name to be reachable by the app, which SELinux denies; on TCP
  (approach 5) it is possible. **Requirement for the product:** derive a session key
  from the handshake and MAC every frame (or use an AEAD); that costs CPU, not round trips. Mitigations: an unpredictable name (`adb2-` + 64 random bits from the
  host's secret record) and, on a failed proof, fall back to stock/`exec:` (ADR-0004 rule 2) and report
  `fallback_reason: "agent socket squatted"`.
- *Same threat model as today* (`docs/agent-protocol.md`): code already running as the shell uid can read
  the secret file and ptrace the agent; we do not defend against it. Root adbd: keep today's rule (never
  run the agent when adbd is uid 0).
- *Daemonization.* adbd makes every subprocess a session leader (`daemon/shell_service.cpp:337`
  `setsid()`) and runs `exec:` on a raw-mode PTY (`:841-846`), relying on the PTY's SIGHUP when the master
  closes (comment at `:835-839`) [C]. Measured: a daemon that has done its own `setsid()` survives the
  stream end and `adb kill-server` [M]. Race found: with a bare `exec:agentd start …` the daemon sometimes
  vanished when the starting process exited before its child had called `setsid()`. Likely cause [E]: the
  exiting session leader's terminal hangup sends SIGHUP to the still-grouped child. Making the parent
  `waitpid()` the intermediate child (which has left the session by then) fixed it: 6/6 manual starts,
  then 8 rounds × 10 `miss_then_start` starts per run, all answered. Side finding: `docs/agent-protocol.md`
  says `exec:` has no PTY; it has one, in raw mode (bytes are clean, as the agent's tests show).
- *ADR-0003/0004.* Plain-mode output is unchanged (the agent returns the same bytes as `getprop`;
  verified per run). Any failure before the request is sent (no socket, bad proof, version mismatch)
  falls back silently to the native/stock route.

**Cost.** Medium: `--listen` mode + TTL + thread per connection in `adb2-agent` (~150 lines), auth in
`adb2-proto` (sans-IO, testable), client connect-or-start in `adb2-core::agent`, secret store on host
(`~/.local/state/adb2/<serial-hash>`), tests for squat/bad-proof/TTL. No root needed.

### 2. Host daemon `adb2d` holding the agent session (host process model)

**Mechanism.** A per-user host daemon (started on first use, exits after idle TTL) keeps one
authenticated agent stream per device (approach 1's socket, or today's `exec:` stream) and serves CLI
processes on a 0600 unix socket (`$XDG_RUNTIME_DIR/adb2/d.sock`). A CLI call is: connect unix socket →
one request → one answer. It can also hold `track-devices` and the route table's per-device state.

**Gain.** 2.43 ms on the emulator, 7.8× stock, 1.6× approach 1 [M]. USB [E]: host ~1 ms + one USB round
trip ≈ 2–3 ms → ~25–40× stock. It also makes approach 1's handshake and the adb-server connect a one-time
cost.

**Risks.** A second long-lived process to manage (stale daemon after upgrade: version in the socket
handshake, restart on mismatch); the unix socket must be per-user 0600 (the probe uses umask 077); on
Windows (LeziBook runs adb in WSL2) a named pipe or loopback + token is needed. Serialising all CLI calls
through one agent stream needs request ids (the v2 protocol already has them). If the daemon dies, the
CLI falls back to approach 1, then to native/stock — three tiers, each measured.

**Cost.** Medium-high: daemon lifecycle, IPC protocol (reuse `serve --stdio` JSON-RPC over the unix
socket), Windows story. Most of it already exists in `serve` (`crates/adb2-cli/src/serve.rs`).

### 3. Cache the verification instead of re-checking every call (caching)

**Mechanism.** Today each new process runs `sha256sum`+`stat`+`id` on a second stream. Instead: verify
once (deploy time, the checked path) and store `(serial, boot_id, path, inode, mtime, size, sha256)` on
the host; a later process trusts the record while the agent's HELLO hash matches it and the device's
`boot_id` is unchanged. With approach 1 the resident agent reports its own `/proc/self/exe` hash and
`boot_id` in the handshake, and the host checks it against the record; the full file check runs once per
boot (or on any mismatch).

**Gain.** Without residency: `exec_real_agent_nocheck` 8.5 ms vs today 20.8 ms (2.4× faster, 2.2× stock)
[M] — but still 0.91× of the native route (7.7 ms), so for one-shot getprop alone it does not beat the
native route; it is worth it for ops where the agent saves forks (many props, stat+read, hashing). With
residency it is what keeps approach 1's miss path at ~10 ms.

**Risks.** The record can go stale if something replaces the file without changing (inode, mtime, size)
— only possible for code with the shell uid, already outside the threat model. HELLO is self-reported;
the record binds it to a verification done earlier, which is no weaker than today's race-prone
check-then-exec (`agent-protocol.md` says the check never bound the process anyway).

**Cost.** Small: a host cache file + boot_id in HELLO (protocol v3 field).

### 4. Do not ask the device: host cache of `ro.*` keyed by the adb transport id (avoid the work)

**Mechanism.** `ro.*` properties cannot change until reboot once set: init refuses a second set
("ro.* properties are actually write-once", `system/core init/property_service.cpp:399-402` at
android-17.0.0_r2) [C]. The adb server gives
every transport a new id from a counter (`transport.cpp:292-295` `NextTransportId`) [C]; `host:tport:serial:`
returns it (`adb-protocol.md`). Cache `(transport id, name, value)` on the host; a hit costs one host-only
request. On a miss the same socket is already switched to the device, so the fallback costs no extra
connect (`tportcache.c`).

**Gain.** Hit 1.61–1.78 ms, 10.9–12.0× stock and ~4.5× native on the emulator [M]; the hit never touches
the device, so on USB it should be the same ~2 ms [E] (~40×). Miss 7.89 ms (one `exec:getprop`), the same
as the native route.

**Risks.** A reconnect that keeps the transport object keeps the id (`transport.cpp:274`
`register_transport(attempt.transport)` on reconnect) [C], and a reboot over TCP/wifi might be such a
reconnect. Measured on the emulator: id 2 → 7 across `adb reboot` and the cache missed [M,
`tport-reboot-20261221-012340/verify.txt`]; USB and wifi reboots are untested. Safer key: transport id **and**
`boot_id` checked once per transport by the daemon (approach 2), or let only `adb2d` own the cache (it sees
`track-devices` offline/online edges). Only `ro.*` props that were set when cached; a value that was unset
can be set later. `adb kill-server` resets the counter: ids restart at 1 and could collide with a
cached id from the old server → the cache file must also hold the server's start time / pid.

**Cost.** Small. Highest ratio of all approaches for the props helpers read most (`ro.product.*`,
`ro.build.*`, `ro.product.cpu.abi` — which `open_with` itself asks).

### 5. `tcp:` instead of an abstract socket (transport alternative)

**Mechanism.** The agent listens on `127.0.0.1:<port>`; the client opens `tcp:<port>` (`socket_spec.cpp:84-132`) [C].
**Gain.** 4.05 ms, 4.7× stock [M] — 0.25 ms slower than abstract; and 50 ms without TCP_NODELAY.
**Risks.** Every app with INTERNET can connect (measured: `connect tcp OK` from `untrusted_app` and
`runas_app`) and can squat the port; only the handshake protects it, it invites connection floods, and
with the probe's handshake (no per-frame MAC) an app could relay it and inject requests (see approach 1).
Not recommended; keep as a fallback for hypothetical devices where adbd lacks `localabstract:`.
**Cost.** Trivial once approach 1 exists.

### 6. `localfilesystem:` socket in a 0700 dir (kernel/OS + SELinux)

**Mechanism.** A filesystem socket gets uid + mode checks from the kernel, which would make the secret
unnecessary. **Measured dead end** on API 37 (the two candidate directories found): `shell` may not create a `sock_file` in `/data/local/tmp`
(`avc: denied { create } … shell_data_file tclass=sock_file`), and in `/data/local/tests`
(`shell_test_data_file`, where `shell` may create sockets, `private/shell.te:350`) adbd is refused
`{ write }` on the socket (`private/adbd.te:220-222` grants dir/file/lnk_file only) [M][C]. No other shell-writable directory on `/data` with a usable label was found
(`file_contexts`: `/data/local/tmp` → `shell_data_file`, `/data/local/tests` → `shell_test_data_file`).
**Gain.** None available. **Cost.** — (recorded so nobody retries it).

### 7. Make first deploy and start cheaper (protocol: sync vs `exec:head -c`)

**Mechanism.** First deploy (493 ms today [M, brief]) streams the agent through `exec:head -c N` then
verifies. Alternatives: `sync:` SEND (`file_sync_protocol.h`) with mode 0755 set in the SEND header (saves
the `chmod`), or `abb_exec:`-free `exec:` with `cat`; strip and `opt-level="z"`/static the agent (392 KB →
~150 KB [E]) to cut transfer and the self-hash in HELLO; start the daemon right after push in the same
stream. **Gain.** [E] 493 → ~150–250 ms; it only happens once per agent version per device.
**Risks.** Low. **Cost.** Small. Not probed: below the top three on value.

### 8. Speculative warm-up (caching/speculation)

**Mechanism.** `adb2d` (approach 2) watches `track-devices`; when a device comes online it deploys/starts
the resident agent and opens its session before any CLI call asks, and pre-reads the `ro.*` set of
approach 4. **Gain.** Moves the 10.6 ms miss (and the first-deploy cost) off the critical path [E]; the
first CLI call after boot gets the hostd number (2.4 ms) instead of the miss number.
**Risks.** Starting processes on devices nobody asked about: must be opt-in or limited to devices
already used with adb2 (a host record exists). **Cost.** Small once approach 2 exists.

### 9. Framework API instead of a binary: `abb_exec:` (Android framework angle)

`abb_exec:` (API ≥ 30) runs a Binder `cmd` service inside the long-lived `abb` helper without forking
`sh` (`adb-protocol.md`, services). It is fork-free and needs no deploy, but it reaches only binder
services (`package`, `activity`, `settings`…), not properties or files, and its per-call cost is a
service lookup + binder call in system_server. Useful for `pm`/`am`/`settings` helpers (stock `pm list
packages` is the 0.85× miss in the brief), not for this question. Not probed.

### 10. Transport/hardware view (USB)

Everything above removes *device forks and round trips*; on USB each removed exchange is worth more.
Stock `getprop` ≈ 82 ms on the S24 [M, brief] is dominated by fork + round trips, so the resident paths
should gain *more* on USB than on the emulator, not less [E]. The open number is the per-exchange round
trip of a small adb packet on USB 2.0 (needed for the estimates in 1, 2 and 4). A phone run of
`bench/probes/agent-cold-start/run.sh` with `LABEL=usb-phone` measures all rows at once.

## Lifecycle checks [M] (`bench/results/agent-cold-start/security-lifecycle-*/lifecycle.txt`)

- Idle TTL: a daemon with TTL 3 s is gone after 5 s idle.
- Two hosts on one device: two daemons with different secrets and names coexist; each refuses the other's
  hello (no proof).
- Survival: the daemon survives the end of the `exec:` stream that started it and `adb kill-server` +
  restart. A device reboot kills it (expected; next call takes the miss path).
- Footprint: idle daemon VmRSS ≈ 1.6 MB (C probe; the Rust agent will be larger, measure).
- Upgrade: name the socket after the agent version (`adb2-<hash12>-<rand>`); an old daemon is never
  reached by a new client and exits on its TTL. Not separately tested (follows from naming + two-hosts test).

## Ranked recommendation

| rank | approach | expected gain (emulator / USB) | measured (emulator) | risk | cost |
|---|---|---|---|---|---|
| 1 | Resident agent on `localabstract:` + challenge auth + per-frame MAC + idle TTL + once-per-boot verification (1+3) | 5× stock, 2× native / ~10–16× stock [E] | 3.80 ms = 5.0× stock, 2.0× native; miss 10.6 ms = 1.8× stock, 0.73× native [M] | medium (squat → DoS → fallback) | medium |
| 2 | `adb2d` host daemon holding sessions (+ warm-up, 2+8) | 7.8× stock / ~25–40× [E] | 2.43 ms (C client) = 7.8× stock, 3.2× native [M] | medium (daemon lifecycle, Windows) | medium-high |
| 3 | Host `ro.*` cache keyed by transport id (+ boot_id via adb2d) (4) | ~11× / ~40× [E] for `ro.*` | hit 1.61–1.78 ms = 10.9–12.0× [M] | staleness rules | small |
| 4 | Verification cache without residency (3) | 2.2× stock, 0.91× native | 8.5 ms [M] | low | small |
| 5 | Cheaper first deploy (7) | 493 → ~200 ms once [E] | — | low | small |
| 6 | `tcp:` endpoint (5) | 4.7× | 4.05 ms [M] | apps can reach/squat it | trivial |
| — | `localfilesystem:` (6) | — | blocked by SELinux [M] | — | — |

**Build first: #1.** It is the only change that makes `agent.*` calls from a fresh CLI process beat both stock
and the native route (2× native when the socket is up), needs no new host process, and every failure degrades
to today's routes. CLI rule (ADR-0004 rule 4): a one-shot **connects only**; if no socket is up it takes the
native route and may start the daemon in the background for the next call (helpers that make ≥ 2 agent
calls may start it inline: break-even is the second call). **Kill test** (same session, adb2 binary, emulator
and USB phone): connect-hit median ≤ 0.6× `adb2 shell getprop` on both, and the background start adds
≤ 1 ms to the call that triggers it; if the hit is not ≤ 0.6× native on USB, drop the CLI use and keep the
agent for `serve`.
**Then #2** (with #3 inside it): kill test — through the real `adb2` binary (PLAN's 2.0 ms spawn floor
applies, the 2.43 ms here is a C client), a daemon hit ≤ 0.5× native on the emulator and ≤ 0.1× stock on USB,
and a dead daemon costs the next call ≤ 1 ms before it falls back to #1 or native.

## Probes (all committed)

`bench/probes/agent-cold-start/`: `agentd.c` (resident agent stand-in: abstract/tcp/fs listener, challenge
auth, TTL, daemonize), `hostcli.c` (one-shot client for every mechanism), `hostd.c` (host daemon),
`tportcache.c`, `checkcost.sh`, `oneshot.c`, `secprobe.c` + `apk/` (probe app for `untrusted_app` / `runas_app`),
`build.sh`, `setup-device.sh`, `run.sh`, `summarize.py`, `tport.sh`, `security.sh`, `lifecycle.sh`.
Reproduce: `./build.sh && apk/build-apk.sh`, copy release `adb2` + `adb2-agent-aarch64-linux-android` into
`out/`, `ACS_PORT=<port> ACS_SERIAL=<serial> ./setup-device.sh && ./run.sh`, then `./setup-device.sh down`.

## Open

- USB phone run of `run.sh` (`LABEL=usb-phone`): turns every USB [E] above into [M]. Not run here (no phone
  assigned to this agent).
- Does the transport id survive a USB/wifi device reboot? (decides whether approach 3 needs boot_id).
- Root cause of the daemonize race: fixed by `waitpid`; the PTY-hangup explanation is likely, not proven.
- Measured with a C stand-in for the agent and client; the product numbers need re-taking with the
  Rust agent and the `adb2` binary.
