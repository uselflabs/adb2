---
name: team
description: Team workflow - founder, one lead session, worker sessions - on a derived board. Use when the lead assigns you a ticket ("worker #N"), when asked to lead, for a progress digest ("status"), or to set the workflow up in a project.
argument-hint: "lead | worker <#issue> | status | setup"
---

A small team: the **founder** (the human) sets goals and decides escalations; one **lead** session runs the board and keeps the founder's channel quiet; **worker sessions** (one terminal tab each, named `worker-1`, `worker-2`, ...) each own one ticket and run its pipeline as their own subagents. Every session runs in the same permission mode, or messages between them wait for the founder's approval. Everyone writes to the board, nobody narrates. The project's **binding** (`docs/agents/team.md`) fills in what this skill leaves generic: tracker, pipeline, WIP limit, definition of done, merge policy, what counts as a founder decision. Read it first; if it is missing, follow [setup.md](setup.md).

## Pick your role from the argument

- `lead`: follow [lead.md](lead.md).
- `worker <#issue>`: follow [worker.md](worker.md).
- `status`: run `board.sh --active`, then reply with the **digest** (below). Nothing else.
- `setup`: follow [setup.md](setup.md).

## The board is the only record

The tracker issue is the single source of truth: chat, memory and messages between sessions are nudges, never the record. A claim that is not on the board did not happen. Board state is **derived**, never set by hand, by `board.sh` (GitHub, needs `gh` and `jq`; `--active` for the short form):

| State | Derived from |
|---|---|
| backlog | open, not labelled ready |
| ready | ready label, no open blocker, no claim |
| doing | a `CLAIM` or `STATUS` comment, no PR yet |
| review | an open PR that closes the issue |
| blocked | an open blocker, the `needs-founder` label, or a last line `ASK` |
| done | closed |

## Board lines

Every comment a team member writes starts with one of these words on its first line, so `board.sh` and the lead read progress without reading prose:

- `CLAIM <who> branch=<b> worktree=<path>`: ownership. `<who>` is the session name or agent id: every session shares one GitHub login, so the assignee field cannot say who holds a ticket.
- `STATUS <stage> | done: <one line> | next: <one line> | evidence: <links>`: the async standup. Written only at a checkpoint: claim, PR opened, each pipeline stage handed back, done.
- `ASK <question> | options: <a / b> | recommend: <x> | default: <what happens if nobody answers by when>`: an escalation, plus the `needs-founder` label.
- `RELEASE <who> reason=<why>`: gives a ticket back (finished, stuck, or reclaimed by the lead).
- `AGREE <peer> <what>`: a decision two workers reached about a shared seam. Both post it on their own issue. It records, it does not change state.

Evidence is a link or path (PR, CI run, test output, result dir), never an adjective.

## The digest

What the founder sees when they ask for progress, built from `board.sh --active` output alone:

1. One line: counts per state, and what shipped since the last digest.
2. `ASK`s waiting on the founder, each with its recommendation and default.
3. A table of `doing` / `review` / `blocked` tickets: `#n`, state, last board line, evidence link.

At most about 15 lines. Ready and backlog tickets appear only as counts.
