# Team binding: adb2

How the `/team` skill (`.claude/skills/team/`) runs on this repo. The skill is generic; everything adb2-specific is here.

## Tracker
GitHub Issues on `USelfLabs/adb2`, per `docs/agents/issue-tracker.md`. Ready label: `ready-for-agent`. Escalation label: `needs-founder`.

## Sessions
Lead and workers open in the main checkout (`/Users/tronglb/Task/adb2`), on `main`, and never switch branches there. Each worker builds in its own worktree under the worktree root `/Users/tronglb/Task/adb2-wt/<short-branch>` (absolute path), and owns its own emulator on a private port (device-lab skill).

## Per-assignment facts
The lead puts these in every assignment, and the worker in every subagent prompt:
- Ports 5130-5145 only, a narrowing of device-lab's 5130-5199. Port 5146 is the USB phones' server (A32, A04), 5147-5199 are left to sessions outside the team, and 5037 is never used.
- Each worker gets its own slice, and its subagents stay inside it (two agents once shared an emulator by accident):

  | Session | adb server ports | emulator console ports (even, inside device-lab's 5560-5584) |
  |---|---|---|
  | worker-1 | 5130-5134 | 5560, 5562, 5564, 5566 |
  | worker-2 | 5135-5139 | 5568, 5570, 5572, 5574 |
  | worker-3 | 5140-5144 | 5576, 5578, 5580, 5582 |
  | lead | 5145 | 5584 |

  Never put an emulator console on a server port (5130-5199): console N also takes N+1.
  Inside a slice, every subagent that runs at the same time gets its own server port and console, written in its prompt (e.g. reviewer 5130, compat-auditor 5131). Two agents on one port see each other's traffic and invalidate each other's results.
- Only the 5146 server opens USB. The project settings set `ADB_USB=0` for every session, so a server you start never grabs a phone from 5146 (`adb.cpp:1258`, android-17.0.0_r2). Never pass `ADB_USB=1` to your own server; use the phone through 5146 with the lease. If the 5146 server itself must be restarted, the lead does it, with `ADB_USB=1`.
- The USB phones on 5146 (A32, A04) take one agent at a time each. Message the lead `A32 take #<n>` (or `A04 take #<n>`) before using it and `… release` after; the lead grants it in order. Workers never stop or restart the 5146 server.
- Host load: an emulator may run beside the A32 while load1 < 8 (`sysctl -n vm.loadavg`). The same-session stock drift gate (adb-bench, <=15%) still decides whether a bench run counts.
- Worktree root: `/Users/tronglb/Task/adb2-wt/`.

## Pipeline
The worker session runs each stage as a fresh subagent, so no one judges their own work (CLAUDE.md, Workflow):
1. `implementer`: builds the ticket test-first in the worker's worktree and opens the PR, whose body says `Closes #<n>`.
2. `reviewer`: finds and proves bugs in the diff. Findings go back to stage 1.
3. `compat-auditor`: byte-for-byte diff against stock adb, for any user-visible command.
4. `perf-auditor`: only when the PR claims a speedup.

## Definition of done
Every `STATUS` links evidence per CLAUDE.md's evidence rule.
- implementer: the PR, plus pasted output of nextest, clippy and fmt; a `cmp` differential run for user-visible commands.
- reviewer: a PR comment listing findings, each with its proof, or "no findings" with what was checked. Reviews are comments: one shared GitHub login cannot approve its own PR.
- compat-auditor: the differential run's commands and `cmp` result.
- perf-auditor: a `bench/results/<label>/<ts>/` dir, numbers tagged [M].

## WIP limit
3 tickets counted by `board.sh` as `wip` (held by a worker, or handed back and awaiting merge; PRs from outside the team don't count), and at most 3 worker sessions. Cause: one Mac running emulators on the team's ports (above), and the Windows GPU is shared with another project.

## Priority
Founder order (2026-12-21): what real users run comes first: LeziBook (WSL2 + Windows-side emulators + USB phone; ranked list in #17) and the company PC. Assign in this order:
1. `user-priority` bugs, then `user-priority` features (lowest number first).
2. Bugs a user can hit. Internal test, docs and hardening bugs come after any `user-priority` ticket.
3. Everything else: bugs before features, then the lowest issue number.

The founder's latest answer to an `ASK` overrides this order. The lead adds `user-priority` when a consumer reports a need.

## Merge policy
The lead merges (squash, `--match-head-commit` at the reviewed head) once the PR's pipeline stages are done with clean evidence and CI is green, or CI is skipped by design (the `.github/workflows/ci.yml` paths filter skips docs-only PRs). Then it removes the worktree. The team does not delete merged branches: the repo's git hook blocks forced local deletion, and deleting remote branches is the founder's call. Never force-push, push to main, or rewrite main.

## Founder decisions
Always an `ASK`:
- Anything in LeziBook production: dropping data, R2 objects or backups, DNS, the Cloudflare tunnel or Access, other apps' pods.
- A new or changed ADR, or a breaking change to the CLI contract (`docs/agents/cli-contract.md`).
- Accepting a stock-adb fallback as final, after the ≥5-approach research doc (CLAUDE.md).
- Cutting a release, or anything visible outside the repo.
- Emulator or GPU work on the Windows machine.

## Stale window
2 hours with no board line (`since`) and no new commit on the branch, for a `doing` or `review` ticket with an owner. A `blocked` ticket waits for the founder and is never stale.
