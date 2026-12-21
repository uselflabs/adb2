#!/usr/bin/env bash
# Print the team board for the GitHub repo of the current directory, one JSON line per open issue.
# Usage: board.sh [--active] [ready-label]   (default ready label: ready-for-agent)
#   --active: only doing/review/blocked tickets, then one {"counts":{...}} line. Use it on every lead tick.
# State is derived, never stored: blocked > review > doing > ready > backlog.
# The newest CLAIM / RELEASE / STATUS / ASK comment line is the ownership and progress record.
set -euo pipefail
ACTIVE=0
if [ "${1:-}" = "--active" ]; then ACTIVE=1; shift; fi
READY="${1:-ready-for-agent}"
prs=$(gh pr list --state open --limit 100 --json number,closingIssuesReferences \
  --jq '[.[] | {pr: .number, closes: [.closingIssuesReferences[].number]}]')
gh issue list --state open --limit 500 --json number,title,labels,comments,blockedBy |
jq -c --arg ready "$READY" --argjson prs "$prs" --argjson active "$ACTIVE" '
  [ .[]
    | . as $i
    | ([.comments[] | {at: .createdAt, line: (.body | split("\n")[0])}
        | select(.line | test("^(CLAIM|RELEASE|STATUS|ASK) "))] | last) as $c
    | ([$prs[] | select(.closes | index($i.number))] | first) as $pr
    | ([.blockedBy.nodes[]? | select(.state == "OPEN")] | length) as $blk
    | ([.labels[].name]) as $labels
    | { n: .number, title,
        last: (if $c then "\($c.at) \($c.line)" else null end),
        pr: ($pr.pr // null),
        state: (if $blk > 0 or ($labels | index("needs-founder")) or ($c.line // "" | test("^ASK ")) then "blocked"
                elif $pr then "review"
                elif ($c.line // "" | test("^(CLAIM|STATUS) ")) then "doing"
                elif ($labels | index($ready)) then "ready"
                else "backlog" end) } ]
  | if $active == 1
    then (.[] | select(.state == "doing" or .state == "review" or .state == "blocked")),
         {counts: (group_by(.state) | map({key: .[0].state, value: length}) | from_entries)}
    else .[] end'
