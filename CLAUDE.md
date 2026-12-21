# adb2

A Rust reimplementation and accelerator of Google's platform-tools `adb`. It is faster, it bundles multi-step helpers, and it is built for AI agents to drive.
Plan, baseline and per-class x100 targets are in `docs/PLAN.md`. The architecture decision is in `docs/adr/0001-architecture.md`. Wire-format facts are in `docs/research/adb-protocol.md`.

## Evidence rule

Every claim needs evidence: a speed number, "it works", "it is compatible", or a protocol fact.
- **Performance:** a number is real only as a saved run in `bench/results/<label>/<ts>/`, taken alongside stock adb in the same session. Follow the `adb-bench` skill. Tag every number [M] measured, [C] cited with source, or [E] estimate (see PLAN legend).
- **Behaviour:** prove it with a test that was red before the fix and green after it, or with a differential run against stock adb that compares bytes (`cmp`), not just exit codes.
- **Protocol:** cite the AOSP header or source line (`adb.h`, `file_sync_protocol.h`, `shell_protocol.h`, `client/*.cpp`). Headers win over `docs/dev/*.md`, which are partly stale.
- When a target can't be met, the deliverable is the measured ceiling plus its cause (profile with `samply`). Report "missed, here's why" with the data.
- **Slower than stock or looks infeasible → explore before falling back (user rule, 2026-12-21, applies to every feature).** Write `docs/research/<topic>.md` with ≥5 genuinely different approaches (protocol, host process model, device process model, OS/kernel, Android framework, transport, caching/speculation, avoiding the work), probe the top 2–3 with same-session [M] numbers, and open issues for the winners. Stock fallback (ADR-0004) is the safety net, not the answer.

## Shared-machine safety

The adb server on **port 5037** and the AVDs are shared with other sessions and tools.
- Every device command, test and benchmark runs with `ANDROID_ADB_SERVER_PORT` set to a private port in 5130–5199. Start emulators with `-read-only` on your own console port. Follow the `device-lab` skill.
- Stop only the emulator PID and the server port you started.
- `.claude/settings.json` sets `ANDROID_ADB_SERVER_PORT` to a non-numeric placeholder, so a bare `adb`/`adb2` call fails ("must be a positive number", AOSP `client/commandline.cpp`; adb2: "bad server port") instead of autostarting a server on 5037. Set your assigned port inline (`ANDROID_ADB_SERVER_PORT=51xx adb ...`) or `export` it first. Backstop: a PreToolUse hook (`.claude/hooks/guard-adb-port.sh`, best-effort regex, no parser) blocks an adb/adb2 command that spells a route to 5037 (`=5037`, `-P 5037`, `-L …:5037`, an empty or unset port variable, `env -u`/`env -i`). A call that must touch 5037 is the user's to run (`! <command>`).
- Git: work on feature branches and open PRs. A PreToolUse hook (`.claude/hooks/block-dangerous-git.sh`) blocks force pushes, pushes to main, and destructive resets.

## Commands

- Build: `cargo build --workspace`. Release (for benchmarks only): `cargo build --release -p adb2-cli`.
- Test: `cargo nextest run --workspace`. Lint: `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check`.
- Bench: `bench/run.sh` (env vars in its header), then `bench/compare.py`. Raw-protocol probes go in `bench/probes/`.
- Android helper: `cargo build -p adb2-agent --target aarch64-linux-android` (NDK 28 linker set in `.cargo/config.toml`, an absolute path for this machine; verified by running the binary on the emulator).

## Layout rules

- `adb2-proto` is sans-IO: codecs only, with no sockets, async or filesystem. That is what keeps it fuzzable and unit-testable without a device.
- Agent-facing output: `--json` on every command, NDJSON for streams, stable typed exit codes (PLAN §4), nothing interactive, and every wait has a timeout.
- Comments say *why*: a reason, an invariant, a limit, or a source. Never *what* the next line does, and never commented-out code (git keeps history). A comment that contradicts the code is a bug: whoever changes the code updates or deletes the comments around it in the same commit.
- Cite AOSP with its tag and path, e.g. `client/commandline.cpp:1669 (android-17.0.0_r2)`, so the line can be checked again after upstream moves.
- Read comments as hints, not facts. When a comment and the code disagree, trust the code (and its tests), and fix or report the comment.

## Workflow

- Workflow (vendored from mattpocock/skills, see `.claude/skills/VENDORED.md`): `/grill-with-docs` before a design, `/to-spec` → `/to-tickets` → `/implement`, `tdd`, `diagnosing-bugs` (including perf regressions), `codebase-design`, `research`, `/handoff`.
- Project skills: `adb-bench`, `device-lab`.
- **Worktrees** (user rule, 2026-12-21): every git worktree — implementer, reviewer, auditor or scratch — lives in `../adb2-wt/<short-branch>` (next to the repo: `/Users/tronglb/Task/adb2-wt/` on this machine). Do not create other `adb2-*` folders beside the repo, and do not leave worktrees in `.claude/worktrees/` or a scratchpad. Never check out branches in the main checkout. Once a PR merges or a review ends, `git worktree remove` its worktree (first check for uncommitted work; save repro tests or patches to the issue) and `git worktree prune`.
- Team workflow (founder → lead → workers, board-only status): `/team` skill, binding in `docs/agents/team.md`.
- Agents (`.claude/agents/`), run per ticket in this order: `implementer` builds the ticket test-first → `reviewer` finds bugs in the diff and proves each one → `compat-auditor` diffs adb2 against stock adb byte-for-byte → `perf-auditor` tries to falsify any speedup claim. Use a fresh agent for each step, so no reviewer judges its own work. Models are pinned in frontmatter: implementer and compat-auditor run sonnet and execute tickets that opus has already planned; reviewer and perf-auditor run opus because they judge.

## Agent skills

### Issue tracker

GitHub Issues on `USelfLabs/adb2`, via `gh`. See `docs/agents/issue-tracker.md`.

### Domain docs

Single-context: `GLOSSARY.md` (created lazily) and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
