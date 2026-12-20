# Vendored skills

Copied from https://github.com/mattpocock/skills at commit
`6634aff3416b6cd9cc6ac825ab68349096ff35eb` (MIT). Read before install; edit freely.
Update: re-download that repo at a newer SHA and diff, don't overwrite local edits blindly.

mattpocock: grilling, grill-me, grill-with-docs, domain-modeling, codebase-design,
to-spec, to-tickets, implement, implement-spec, tdd, diagnosing-bugs, research, prototype,
setup-matt-pocock-skills, wayfinder, handoff, writing-for-agents, git-guardrails-claude-code.

Project-owned (not vendored): skills adb-bench, device-lab; agents in ../agents/.

Not installed: triage (no tracker yet), the in-progress/*, TS-only and misc skills, and mattpocock `code-review`
(its name collides with Claude Code's built-in `code-review`; `implement`/`tdd` calls to it resolve to the built-in).

Known gap: `to-spec`/`to-tickets` apply the `ready-for-agent` label, but triage labels are only created when `triage`
is installed. On a GitHub tracker, create that label once (`gh label create ready-for-agent`) or vendor `triage` after reading it.
Read in full before vendoring: all SKILL.md files. Reference files (prototype LOGIC/UI, codebase-design DEEPENING/DESIGN-IT-TWICE,
domain-modeling formats, setup templates) were scanned for commands and links, not read line by line.

git-guardrails was applied (project scope) as `.claude/hooks/block-dangerous-git.sh`, customised to allow feature-branch pushes.
