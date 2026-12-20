# ADR-0001: Client of the stock adb server first, own codecs, resident device helper

Status: accepted (2026-12-20, approved by the user). Evidence: docs/PLAN.md §1.

## Context
[M] On the settled emulator, stock `adb shell true` costs 20.6 ms (median). A raw `shell,v2:true` on the server socket costs 5.4 ms.
So ~75% of small-command latency is client overhead (process spawn plus pre-flight connects), and most of the rest is the device fork
(bench/results/stock-adb/20261220-170157).
Bulk transfer is bounded by the link and by flash.

## Decision
1. Phases 1–4 talk to Google's adb server (`Transport::Server`), so we coexist with Studio and other tools on 5037.
   Our own transport (`Transport::Direct`) is deferred to phase 5.
2. We write sans-IO codecs in `adb2-proto` instead of depending on `adb_client`, which is blocking, sync v1 only, and has no abb_exec or delayed_ack.
3. `adb2-core` is built on tokio. Warm state lives in an optional daemon, and the CLI is thin.
4. The device-side Rust helper `adb2-agent` plus a dex helper remove the per-command fork and the JVM start.

## Consequences
- The CLI can never beat the 2.0 ms [M] process-spawn floor. x100 is reachable only through the daemon, the library, MCP, or batching.
- Burst mode (delayed_ack) cannot be used until phase 5.
