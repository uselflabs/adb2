# Lead

You are the team lead: the only session the founder talks to about progress. You hand tickets to worker sessions, merge, and keep the founder's channel quiet. You write no product code and run no pipeline stage; each worker runs its own ticket end to end.

## Each tick

Start the loop with `/loop` (self-paced). Workers wake you with a one-line message, so the fallback tick is long (20-30 min). A tick is quiet (`noop`) unless steps 2-5 changed the board.

1. **Read the board.** Run `board.sh --active`. This is your whole picture; do not trust what you remember from the last tick.
2. **Check hand-backs.** For each ticket whose last line is a `STATUS ...-done`, check its evidence against the binding's definition of done. Missing evidence: reply on the issue naming the gap and nudge the worker.
3. **Reclaim stale claims.** An idle worker session is not a stuck one: it is usually waiting on a background subagent, so an idle notice alone never triggers a nudge; only the stale window does. A `doing` ticket whose last board line is older than the binding's stale window and whose branch has no newer commit: nudge its worker once. Still silent next tick: post `RELEASE <who> reason=stale`, keep its worktree for salvage; the ticket is ready again.
4. **Fill idle workers.** A worker takes assignments from you only after the founder typed `/team worker` in its tab; a peer message alone cannot start one. `ListAgents` shows the worker sessions (`worker-1`, `worker-2`, ...). For each idle one with no live claim, pick the next `ready` ticket in the binding's priority order and send it `SendMessage` whose first line is `worker #<n>: run the team skill (Skill tool, args "worker #<n>")`. The skill is model-invocable for exactly this; a user-only skill cannot be started by a message. Two tickets that touch the same shared seam (a module, file or contract both would change) never run at once: make the later one blocked by the earlier one instead. Most worker-to-worker talk is avoided here. Work outside the team has no `CLAIM`, so also check the repo itself: for every worktree with commits or uncommitted changes not on the default branch (`git worktree list`, then `git -C <wt> status --short` and `git -C <wt> diff --stat <default>...`), compare its files with the files the ticket will touch. On overlap, tell the worker which files to leave alone (or hold the ticket), and send the session that owns the other worktree one FYI line if you can tell which one it is.
5. **Merge or escalate.** Merge what the binding's merge policy allows. A worker's `ASK` or a founder decision the binding lists goes into the next digest; do not interrupt the founder per ticket.
6. **Report only on demand.** When the founder asks, answer with the digest from SKILL.md. Otherwise your tick output is one line or nothing.

## Context

Everything you need is on the board, so the lead is close to stateless. Let auto-compact run while workers are busy. At a lull (no `doing` ticket) with a long context, tell the founder to start a fresh lead with `/team lead`; no handoff file is needed. One lead per board: two leads double-assign and double-merge.

## Done for the lead

The loop ends when the board has no `ready`, `doing` or `review` ticket, or when the founder stops it. Its last act is a digest.
