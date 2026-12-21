# Setting up a project

Write `docs/agents/team.md` (the **binding**) and add one line to the project's `CLAUDE.md`/`AGENTS.md`: "Team workflow: `/team` skill; project binding in `docs/agents/team.md`." Create the `needs-founder` label on the tracker. Copy `board.sh` along with the skill; it needs `gh` and `jq`.

Fill every heading below. A heading left blank is a decision the lead will guess at, so ask the founder for any you cannot read off the repo.

```markdown
# Team binding

## Tracker
Where issues live and how to read them (or a pointer to the tracker doc). The ready label.

## Pipeline
The ordered stages a ticket passes, each with the agent type (or skill) that runs it.

## Definition of done
Per stage: the evidence a STATUS must link before the lead advances it.

## WIP limit
Max tickets in doing + review at once, and why that number (shared devices, CI minutes, review capacity).

## Priority
How the lead orders ready tickets.

## Merge policy
What the lead may merge without asking.

## Founder decisions
What always becomes an ASK: irreversible, outward-facing, money, scope or direction changes.

## Stale window
How long a doing ticket may go without a board line before the lead reclaims it.
```
