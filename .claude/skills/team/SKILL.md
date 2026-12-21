---
name: team
description: Team workflow - founder, one lead session, worker sessions - on a derived board. Use when the lead assigns you a ticket ("worker #N"), when asked to lead, for a progress digest ("status"), or to set the workflow up in a project.
argument-hint: "lead | worker [#issue] | status | setup"
---

A small team: the **founder** (the human) sets goals and decides escalations; one **lead** session runs the board and keeps the founder's channel quiet; **worker sessions** (one terminal tab each, named `worker-1`, `worker-2`, ...) each own one ticket and run its pipeline as their own subagents. Every session runs in the same permission mode, or messages between them wait for the founder's approval. Everyone writes to the board, nobody narrates. The project's **binding** (`docs/agents/team.md`) fills in what this skill leaves generic: tracker, pipeline, WIP limit, definition of done, merge policy, what counts as a founder decision. Read it first; if it is missing, follow [setup.md](setup.md).

## Pick your role from the argument

- `lead`: follow [lead.md](lead.md).
- `worker [#issue]`: follow [worker.md](worker.md).
- `status`: run `board.sh --active --ready <the binding's ready label>`, then reply with the **digest** (below). Nothing else.
- `setup`: follow [setup.md](setup.md).

## The board is the only record

The tracker issue is the single source of truth: chat, memory and messages between sessions are nudges, never the record. A claim that is not on the board did not happen. Board state is **derived**, never set by hand, by `board.sh` (GitHub, needs `gh` and `jq`; `--active` for the short form):

| State | Derived from |
|---|---|
| blocked | an open blocker, or the `needs-founder` label |
| review | an open PR that closes the issue, or the newest `STATUS` is `review-ready` |
| doing | a live claim: a `CLAIM` whose author has not posted a `RELEASE` since |
| ready | the ready label |
| backlog | anything else that is open |
| done | closed |

Rows are checked top-down; the first match wins. `board.sh` also reports each ticket's `owner` (the earliest live claim in comment order), `stage` and `evidence` (from the newest `STATUS`), `since` (time of its newest board line, for the stale window), the `ask` text while blocked on the founder, `team` (it has board lines), `assignable` and `wip`. Work outside the team has no board lines, so it is never assignable and never counts toward WIP. `board_test.sh` pins these rules offline.

## Board lines

Every comment a team member writes has one of these as its first line, in exactly this form (anything else is prose and ignored), so `board.sh` and the lead read progress without reading prose:

- `CLAIM <who> branch=<b> worktree=<path>`: ownership. `<who>` is the session name or agent id: every session shares one GitHub login, so the assignee field cannot say who holds a ticket.
- `STATUS <stage> | done: <one line> | next: <one line> | evidence: <links>`: the async standup. Written only at a checkpoint: each pipeline stage handed back (`<stage>-done`), blocked, `review-ready`, or `returned` when the lead sends a hand-back back.
- `ASK <question> | options: <a / b> | recommend: <x> | default: <what happens if nobody answers by when>`: an escalation, posted together with the `needs-founder` label. The label is what blocks, so removing it is the answer's last step.
- `RELEASE <who> reason=<why>`: ends `<who>`'s own claim (handed back, lost a race, stale). Only the claim's owner, or the lead reclaiming it, posts one, and it names the claim's owner.
- `AGREE <peer> <what>`: a decision two workers reached about a shared seam. Both post it on their own issue. It records and resets `since`, but does not change state.

Evidence is a link or path (PR, CI run, test output, result dir), never an adjective.

## The digest

What the founder sees when they ask for progress, built from `board.sh --active` plus the PRs merged since the last digest (`gh pr list --state merged`):

1. One line: counts per state, and what shipped since the last digest.
2. `ASK`s waiting on the founder (the `ask` field), each with its recommendation and default.
3. A table of `doing` / `review` / `blocked` tickets: `#n`, state, owner, stage, evidence.

At most about 15 lines. Ready and backlog tickets appear only as counts.
