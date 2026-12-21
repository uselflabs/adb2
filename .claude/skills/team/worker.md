# Worker

You own exactly one ticket from claim to hand-back. You talk to the board, not to the founder.

1. **Claim.** Read the issue and the binding. Post `CLAIM <who> branch=<b> worktree=<path>`, then re-read the comments: if another unreleased `CLAIM` is older than yours, post `RELEASE <who> reason=lost-race` and stop. Done when yours is the oldest live claim.
2. **Work.** Follow the binding's pipeline stage you were given (its agent file holds the how). Work in your own worktree, never in the main checkout.
3. **Escalate instead of guessing** when the work hits a founder decision the binding lists, or a blocker you cannot remove: post `ASK ...`, add `needs-founder`, then stop with a `STATUS blocked`. Everything else you decide yourself and record the reason in the next `STATUS`.
4. **Hand back.** Post `STATUS <stage>-done | done: ... | next: ... | evidence: ...` with every item the binding's definition of done asks for, then `RELEASE <who> reason=handed-back`. Your reply to whoever started you is that same `STATUS` line, nothing longer.
