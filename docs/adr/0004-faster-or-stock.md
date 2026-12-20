# ADR-0004: Faster or stock — the routing rule, and helpers for every common case

Status: accepted (2026-12-20, decided by the user: "phải tốt hơn adb; nếu tệ hơn hoặc sai thì dùng adb, helper đầy đủ cho mọi case cần có và common").

## Context

adb2 now has native `shell`, `exec-out`, `devices`, a JSON contract (ADR-0003) and a resident on-device agent behind `adb2 serve --stdio`. Measurements show the win is not uniform [M]:

- Native one-shots: 2.7–6× on the emulator, 1.3–1.5× on a USB 2.0 phone (perf audits, PR #27).
- Passthrough to stock costs 1.5–2.4 ms extra (0.84–0.91× of stock) (#28).
- The resident agent wins inside a session (all properties 13.9 ms vs ~82 ms stock on USB, PR #29) but a cold first call from a new process is slower than stock (22.3 vs 20.7 ms emulator, PR #24).

Agents and humans should never have to know which path is faster. adb2 must be at least as good as stock on every call, and much better where it can.

## Decision

1. **Route by evidence.** Every command and helper has a route table entry: `native`, `agent`, or `stock`. A path becomes the default only with a saved same-session measurement showing it is not slower than stock on **both** emulator TCP and a USB phone, and a differential run showing identical output (plain mode) or an equivalent verified result (helpers). Otherwise the default is `stock`. The table lives in code (one place) and in `docs/agents/USING-ADB2.md`.
2. **Correct or stock.** At runtime any native/agent failure that happens before anything may have run on the device falls back to the stock path silently in plain mode and with `via`/`fallback_reason` in JSON mode. After a device-side command may have started, adb2 never retries (the double-run rule from PR #22); it reports.
3. **Passthrough must be free.** The stock path adds ≤0.3 ms over running stock directly (target [E]); until met, #28 tracks the ceiling and cause.
4. **One-shots never pay for a session.** The CLI uses the on-device agent only where a measured one-shot win exists; sessions (`serve --stdio`, `batch`, helpers that make many calls) use it by default.
5. **Helpers for every common case.** A helper replaces a multi-call stock recipe with one call. Each helper ships with: (a) its stock recipe written down and runnable (`--via stock` forces it), (b) a same-session benchmark against that recipe on emulator and USB phone, (c) a verification that both produce the same result, (d) JSON output per ADR-0003 and a bounded wait. If the helper's fast backend is unavailable (agent unsupported, root adbd, missing tools), it runs the stock recipe and says so.
6. **Slower means explore, not settle** (added 2026-12-21, user decision, every feature): a measured loss or an infeasible target triggers a research note with ≥5 approaches from different angles and probes of the best ones before the stock route is accepted as final.
7. **Ambition is measured, never claimed.** Targets stay [E] until a saved run makes them [M]; misses are published with their measured ceiling and cause.

## Consequences

- Every new native path or helper needs a route-table row, a stock recipe and a benchmark before it becomes default; reviews check this.
- `--via stock|native|agent` becomes a global JSON-mode/helper option for A/B runs and as an escape hatch.
- The agent-loop demo (#14) and the showcase measure helpers against their stock recipes, so the page shows the gap per real task, not per syscall.
