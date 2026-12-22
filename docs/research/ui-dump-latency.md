# Why a fresh-process `ui dump` is 30 ms on USB, and what could lower it (#73)

Acceptance 1 of #73 asked for a warm `ui dump` of at most 20 ms on USB. Measured on the A04 (SM-A045F, Android 14, USB 2) [M]:
`bench/results/ui-find/20261222-060508-a04`: one-shot 30.8 ms (36.2 ms through a bash wrapper), `serve` `ui.dump` 18.0 ms,
stock recipe 3154 ms. **Missed for the one-shot, met in `serve` at the median** (28 of the 100 `serve` calls took longer than 20 ms).

## Where the one-shot goes (A04, N=40, load1 6.25 [M], `bench/results/ui-find/20261222-063609-phases/phases.txt`)

| phase | median ms |
|---|---:|
| process start (spawn to `main`) | 5.7 (floor `adb2 --adb2-version` 3.2) |
| host setup, TCP connect, `host:tport` (server) | 0.9 |
| adbd opens the `localabstract:` socket | 1.4 |
| helper greeting | 3.7 |
| handshake reply | 1.9 |
| request to reply: the device's own dump | 16.7 |
| output, exit | 1.3 |
| total | 31.4 |

On the emulator the same probe gives 8.5 ms in total with the dump at 2.7 ms [M]: the USB cost is round trips and a slow device.

**Ceiling.** The device dump (16.7 ms, equal to what `serve` pays: 18.0 ms) plus the process floor (3.2 ms) is already about
20 ms. A one-shot at or under 20 ms is not reachable on the A04 even with a zero-cost handshake. The removable part is greeting
plus handshake, about 5.6 ms, which puts the ceiling of a handshake fold near 26 ms [E] (it assumes the whole greeting wait disappears). `serve` is the form that meets the target at the median.

## Approaches (six different families)

1. **Make the dump itself smaller: #37's compact model (Android framework, main lever).** The 16.7 ms is UiAutomation walking
   the window tree and serialising it, 76 to several hundred nodes of which most are invisible layout containers. A helper op that
   walks only visible, meaningful nodes and emits the compact form with `eN` refs (#37) does less work on the device and moves fewer
   bytes over USB. It is not stock's bytes, so it is a different command (`observe`), not a drop-in `ui dump`. This is the only
   lever on the biggest term. Size of the win: unmeasured; [E] a fraction of the 16.7 ms, to be measured when #37's walker exists.
2. **Fold the handshake into the first request (protocol).** The client sends its nonce and the dump request together, the helper
   answers proof and dump in one reply. Saves the greeting wait and the handshake round trip: about 5.6 ms of 31.4 [M, from the
   table], so about 26 ms [E]. Costs a wire change in `docs/agent-protocol.md`, the Java helper and `ui_helper.rs`, with a downgrade path
   for an older helper. Worth a ticket; does not reach 20 ms by itself.
3. **Resident connection (host process model).** `serve --stdio` keeps the authenticated session: 18.0 ms [M], which meets the
   target at the median (28 of 100 calls took longer than 20 ms); the dump itself is 16.7 of those. Already shipped; an agent that makes more than one call should use it.
4. **A persistent host daemon reused across one-shot processes.** A small host process holds the session, so each `adb2 ui dump`
   only talks to a local socket. Removes connect, open and handshake (about 7.9 ms of the table) but adds a local hop and a second
   process to start, stop and secure; process start (3 to 6 ms) stays. Estimate [E]: about 24.5 ms. Not worth its lifecycle and
   security cost next to approaches 2 and 3.
5. **Keep the tree warm on the device (accessibility-event cache).** An `AccessibilityEvent` listener keeps the last serialised
   tree and answers from memory, so the reply is near zero (up to ~16 ms [E]). Staleness is the risk: an event stream can lag the
   screen or drop events, a window change without events is possible, and the bytes are no longer proved equal to a fresh dump.
   It needs a freshness rule (answer from cache only if no event arrived since, else a live dump) and its own differential against
   stock. Judged: promising for `ui find` loops, not safe as the default of `ui dump` without that proof.
6. **Avoid the work (changed-check).** Ask the helper "has the window content changed since version V" and receive the tree only
   if it has; a caller holding the tree pays one small round trip, not the dump. Same staleness risk as 5 and needs a caller-side
   cache; it fits #37's observe/diff model better than `ui dump`.

## Probing the top three with the data on hand (no new device runs)

- Approach 2: 31.4 - 3.7 - 1.9 = 25.8, about 26 ms [E] (arithmetic on the table, assuming the greeting wait vanishes), above 20.
- Approach 3: measured, 18.0 ms.
- Approach 4: 31.4 minus (service open 1.4 + greeting 3.7 + handshake 1.9 + connect 0.9 = 7.9) plus an assumed 1.0 ms local hop [E]
  is about 24.5 ms, above 20.
- Approach 1 is the one that can move the largest term (16.7 ms), and 5 and 6 the only ones that can take the one-shot below 20 ms
  (by changing what a reply guarantees); none of them is measurable before #37's walker exists.

## Follow-up

Issue draft in the PR body of #181: #37 compact walker as the main lever on the dump cost, handshake fold (about 5.6 ms) second,
event-driven tree cache third.
