#!/usr/bin/env bash
# Print the team board for the GitHub repo of the current directory, one JSON line per open issue.
# Usage: board.sh [ready-label]   (default ready label: ready-for-agent)
# State is derived, never stored: blocked > review > doing > ready > backlog.
set -euo pipefail
READY="${1:-ready-for-agent}"
REPO=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
prs=$(gh pr list --repo "$REPO" --state open --limit 100 \
  --json number,headRefName,closingIssuesReferences \
  --jq '[.[] | {pr: .number, branch: .headRefName, closes: [.closingIssuesReferences[].number]}]')
gh api --paginate "repos/$REPO/issues?state=open&per_page=100" \
  --jq '.[] | select(.pull_request | not) | {n: .number, title, labels: [.labels[].name], blocked_by: (.issue_dependencies_summary.blocked_by // 0), comments: .comments}' |
while read -r row; do
  n=$(jq -r .n <<<"$row")
  last=""
  if [ "$(jq -r .comments <<<"$row")" != "0" ]; then
    # Last CLAIM / RELEASE / STATUS / ASK line wins; that is the ownership and progress record.
    last=$(gh api --paginate "repos/$REPO/issues/$n/comments?per_page=100" \
      --jq '.[] | {at: .created_at, line: (.body | split("\n")[0])} | select(.line | test("^(CLAIM|RELEASE|STATUS|ASK) ")) | "\(.at) \(.line)"' | tail -1)
  fi
  jq -c --arg last "$last" --arg ready "$READY" --argjson prs "$prs" '
    . as $i
    | ([$prs[] | select(.closes | index($i.n))] | first) as $pr
    | ($last | test(" CLAIM ") ) as $claimed
    | {n, title, last: (if $last == "" then null else $last end), pr: ($pr.pr // null),
       state: (if (.blocked_by > 0) or (.labels | index("needs-founder")) or ($last | test(" ASK ")) then "blocked"
               elif $pr then "review"
               elif $claimed or ($last | test(" STATUS ")) then "doing"
               elif (.labels | index($ready)) then "ready"
               else "backlog" end)}' <<<"$row"
done
