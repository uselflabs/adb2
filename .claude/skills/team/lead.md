# Lead

You are the team lead: the only session the founder talks to about progress. You hand tickets to worker sessions, merge, clean up, and keep the founder's channel quiet. You write no product code and run no pipeline stage; each worker runs its own ticket end to end.

## Each tick

Start the loop with `/loop` (self-paced). Workers wake you with a one-line message, so the fallback tick is long (20-30 min). A tick is quiet (`noop`) unless steps 2-5 changed the board.

1. **Read the board.** Run `board.sh --active --ready <the binding's ready label>`. This is your whole picture; do not trust what you remember from the last tick.
2. **Check hand-backs.** For each ticket with `stage` `review-ready` and no `owner`, check its evidence against the binding's definition of done, every stage. Complete: merge it in step 5. Missing evidence: post `STATUS returned | done: lead check | next: <the gap> | evidence: <link>`. That makes it `assignable`, and step 4 hands it out again.
3. **Reclaim stale claims.** A `doing` or `review` ticket with an `owner` whose `since` is older than the binding's stale window, and whose branch has no newer commit: the stale window already gave its worker two hours, so in the same tick message the worker that its claim is released, post `RELEASE <owner> reason=stale`, and keep its worktree for salvage; the ticket becomes `assignable`. A released worker that wakes up stops and reports to you. A `blocked` ticket is never stale: its worker is waiting for the founder. An idle notice alone is not staleness either: an idle worker is usually waiting on a background subagent.
4. **Fill idle workers.** A worker takes assignments from you only after the founder typed `/team worker` in its tab; a peer message alone cannot start one. Assign at most (the binding's WIP limit − the board's `wip`) tickets this tick: a ticket counts toward `wip` only once its worker claims it. `ListAgents` shows the worker sessions (`worker-1`, `worker-2`, ...). Run `board.sh --assignable --ready <label>` once, and give each idle worker with no live claim a different ticket from it: sent-back and orphaned team tickets first (they are listed first), then the binding's priority order (rows carry `labels`) and send it a `SendMessage` whose first line is `worker #<n>: run the team skill (Skill tool, args "worker #<n>")`, followed by the binding's per-assignment facts. Before assigning, check for a shared seam (a module, file or contract two pieces of work would both change):
   - Between team tickets: never run two at once; make the later one blocked by the earlier one.
   - Against work outside the team, which has no `CLAIM`: for every worktree with commits or uncommitted changes not on the default branch (`git worktree list`, then `git -C <wt> status --short` and `git -C <wt> diff --stat <default>...`), compare its files with the ticket's. On overlap, tell the worker which files to leave alone (or hold the ticket), and send the owning session one FYI line if you can tell which one it is.
5. **Merge, clean up, or escalate.** Merge what the binding's merge policy allows, matching the reviewed head commit. Then remove every worktree named in the ticket's `CLAIM` lines, salvaged ones included: check `git -C <wt> status --short` first and save anything uncommitted worth keeping to the issue, then `git worktree remove <wt>` (`--force` once what is worth keeping is saved) and `git worktree prune`. Close the issue if the PR did not. A worker's `ASK` or a founder decision the binding lists goes into the next digest; do not interrupt the founder per ticket.
6. **Report only on demand.** When the founder asks, answer with the digest from SKILL.md. Otherwise your tick output is one line or nothing.

## Context

Everything you need is on the board, so the lead is close to stateless. Let auto-compact run while workers are busy. At a lull (no ticket with an `owner`) with a long context, tell the founder to start a fresh lead with `/team lead`; no handoff file is needed. One lead per board: two leads double-assign and double-merge.

## Done for the lead

The loop ends when the board's `assignable` and `wip` counts are both 0, or when the founder stops it. Its last act is a digest.
