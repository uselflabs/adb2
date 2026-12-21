# Team binding: adb2

How the `/team` skill (`.claude/skills/team/`) runs on this repo. The skill is generic; everything adb2-specific is here.

## Tracker
GitHub Issues on `USelfLabs/adb2`, per `docs/agents/issue-tracker.md`. Ready label: `ready-for-agent`. Escalation label: `needs-founder`.

## Pipeline
Each stage is a fresh agent, so no one judges their own work (CLAUDE.md, Workflow):
1. `implementer`: builds the ticket test-first, opens the PR.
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
3 tickets in doing + review. Cause: one Mac running emulators on private ports 5130-5199 (device-lab skill), and the Windows GPU is shared with another project.

## Priority
Bugs before features, then lowest issue number first, unless the founder's latest answer to an `ASK` sets an order.

## Merge policy
The lead merges (squash) once the PR's pipeline stages are done with clean evidence and CI is green. Never force-push, push to main, or rewrite main.

## Founder decisions
Always an `ASK`:
- Anything in LeziBook production: dropping data, R2 objects or backups, DNS, the Cloudflare tunnel or Access, other apps' pods.
- A new or changed ADR, or a breaking change to the CLI contract (`docs/agents/cli-contract.md`).
- Accepting a stock-adb fallback as final, after the ≥5-approach research doc (CLAUDE.md).
- Cutting a release, or anything visible outside the repo.
- Emulator or GPU work on the Windows machine.

## Stale window
2 hours with no board line and no new commit on the branch.
