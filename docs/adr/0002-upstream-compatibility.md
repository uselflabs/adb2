# ADR-0002: Staying compatible as Google's adb evolves

Status: accepted (2026-12-20, approved by the user). Driven by the requirement that adb2 stay maintainable and extensible
across future Google platform-tools releases.

## Facts [M] (verified 2026-12-20, `tools/upstream/watch.sh`)
- Public AOSP `packages/modules/adb` `main` last moved on 2025-03-25. New public source now arrives as release
  tags (`android-17.0.0_r2` is the newest). The newest `platform-tools-*` tag is 35.0.2, while the installed
  binary is 37.0.0. **The shipped binary is ahead of the public source.**
- Between `main` and `android-17.0.0_r2`, `transport.cpp` **removed** `openscreen_mdns` from the feature list and **added**
  `track_mdns` and `auto_setup_adb_over_wifi`. `adb.h` renamed `ABB_ARG_DELIMETER` → `ABB_ARG_DELIMITER`.
  Yet our Android 17 emulator still advertises `openscreen_mdns` *and* `track_mdns` (`adb features`). Features are added
  and removed between releases, and devices don't match any single source tag.

## Decision
1. **Feature negotiation everywhere.** Every fast path is gated on the server or device feature set (`host-serial:<s>:features`)
   and has a fallback. Unknown features are ignored, and features are never inferred from the Android version.
2. **Passthrough superset.** Any subcommand or flag adb2 doesn't implement is exec'd to the stock `adb` found
   via `$ADB2_STOCK_ADB`, then `PATH`, then the SDK's `platform-tools/adb` (`$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, the per-OS default SDK dir), with the same argv and the same port env. New Google features work on day one, and output says `via: stock-adb`.
3. **The installed stock binary is the behavioural oracle.** Compatibility is defined as matching what it does
   (`bench/run.sh BENCH_VERIFY_ONLY=1`, `compat-auditor`), not what the docs say. Source diffs only tell us where to look.
4. **Pinned upstream.** `tools/upstream/PINNED` records the AOSP tag/sha and the platform-tools build adb2 is verified against.
   `tools/upstream/watch.sh [ref]` diffs the protocol-relevant files (headers, feature list, install/sync clients, service docs)
   between the pin and the newest release tag. It exits 1 on change.
5. **Upgrade procedure** for a new platform-tools or AOSP tag:
   1. Run watch.sh.
   2. For each change, add or adjust a codec test whose bytes come from the new source.
   3. Run the differential suite against the new binary.
   4. Re-baseline.
   5. Bump PINNED in the same commit.
6. **Codec isolation.** All wire knowledge lives in `adb2-proto` (sans-IO). Reacting to a protocol change touches one crate,
   and its tests run without a device.
7. **Extension via the `Op` registry.** A helper is one module, and CLI, JSON schema, batch and MCP are derived from it.
   The JSON output schema is versioned (`"schema": N`), changes are additive only within a major version, and agents can pin a version.

## Consequences
- Passthrough costs stock-adb speed for unimplemented commands, which is honest and measurable (~1×).
- We need CI (or a scheduled agent) that runs watch.sh and the verify-only differential suite on every platform-tools update.
- Undocumented behaviour in a closed-source-ahead binary can only be discovered differentially. Each such quirk gets a recorded
  case in the compat suite.
