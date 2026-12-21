# Setting up a project

Write `docs/agents/team.md` (the **binding**) and add one line to the project's `CLAUDE.md`/`AGENTS.md`: "Team workflow: `/team` skill; project binding in `docs/agents/team.md`." Create the `needs-founder` label on the tracker. Copy `board.sh` and `board_test.sh` along with the skill; they need `gh` and `jq`. Run `bash board_test.sh` once.

Fill every heading below. A heading left blank is a decision the lead will guess at, so ask the founder for any you cannot read off the repo.

```markdown
# Team binding

## Tracker
Where issues live and how to read them (or a pointer to the tracker doc). The ready label, which the lead passes to `board.sh --ready`.

## Pipeline
The ordered stages a ticket passes, each with the agent type (or skill) that runs it.

## Definition of done
Per stage: the evidence a STATUS must link before the worker moves on and the lead merges.

## WIP limit
Max tickets counted as `wip` at once (held by a worker, or handed back and awaiting merge), and why that number (shared devices, CI minutes, review capacity). The lead enforces it when assigning.

## Priority
How the lead orders ready tickets.

## Merge policy
What the lead may merge without asking.

## Founder decisions
What always becomes an ASK: irreversible, outward-facing, money, scope or direction changes.

## Per-assignment facts
What every worker and subagent prompt must carry because no file in the repo says it: port ranges, worktree root, shared hardware.

## Stale window
How long a doing or review ticket with an owner may go without a board line before the lead reclaims it.
```
