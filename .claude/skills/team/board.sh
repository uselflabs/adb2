#!/usr/bin/env bash
# Print the team board for the GitHub repo of the current directory, one JSON line per open issue:
#   {n, title, state, owner, since, last, pr, ask}
# Usage: board.sh [--active] [--ready LABEL] [--from ISSUES.json --prs PRS.json]
#   default ready label: ready-for-agent. --from/--prs read GraphQL issue nodes and PR rows from files
#   instead of GitHub (board_test.sh uses them).
#   --active: only doing/review/blocked tickets, then one {"counts":{...}} line. Use it on every lead tick.
# State is derived, never stored (SKILL.md, "The board is the only record"):
#   blocked  an open blocker, or the needs-founder label
#   review   an open PR that closes the issue, or the newest STATUS is "review-ready"
#   doing    a live claim: a CLAIM whose author has not RELEASEd since
#   ready    the ready label
#   backlog  anything else
# Board lines are read only from a comment's first line, in their exact form, from the newest 100 comments.
set -euo pipefail
ACTIVE=0
READY=ready-for-agent
FROM=""
PRS_FILE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --active) ACTIVE=1 ;;
    --ready) READY="$2"; shift ;;
    --from) FROM="$2"; shift ;;
    --prs) PRS_FILE="$2"; shift ;;
    *) echo "board.sh: unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
issues() {
  if [ -n "$FROM" ]; then jq -c '.[]' "$FROM"; return; fi
  read -r OWNER NAME < <(gh repo view --json owner,name --jq '"\(.owner.login) \(.name)"')
  gh api graphql --paginate -F owner="$OWNER" -F name="$NAME" -f query="$QUERY" \
    --jq '.data.repository.issues.nodes[]'
}
if [ -n "$PRS_FILE" ]; then prs=$(cat "$PRS_FILE"); elif [ -n "$FROM" ]; then prs='[]'; else
prs=$(gh pr list --state open --limit 1000 --json number,closingIssuesReferences \
  --jq '[.[] | {pr: .number, closes: [.closingIssuesReferences[].number]}]')
fi
QUERY='query($owner:String!,$name:String!,$endCursor:String){repository(owner:$owner,name:$name){
  issues(states:OPEN,first:50,after:$endCursor){pageInfo{hasNextPage endCursor}
    nodes{number title labels(first:50){nodes{name}} issueDependenciesSummary{blockedBy}
          comments(last:100){nodes{createdAt body}}}}}}'
issues |
jq -sc --arg ready "$READY" --argjson prs "$prs" --argjson active "$ACTIVE" '
  [ .[]
    | . as $i
    | [ .comments.nodes[]
        | {at: .createdAt, l: (.body | split("\n")[0] | sub("\r$"; ""))}
        | select(.l | test("^(CLAIM|RELEASE) \\S+( |$)|^STATUS \\S+ \\||^ASK .+\\|"))
        | . + {word: (.l | split(" ")[0]), who: (.l | split(" ")[1])} ] as $lines
    | (reduce $lines[] as $x ({};
         if $x.word == "CLAIM" then (if has($x.who) then . else .[$x.who] = $x.at end)
         elif $x.word == "RELEASE" then del(.[$x.who])
         else . end)) as $live
    | ($live | to_entries | sort_by(.value) | first) as $owner
    | ([$lines[] | select(.word == "STATUS")] | last) as $status
    | ([$lines[] | select(.word == "ASK")] | last) as $ask
    | ([$prs[] | select(.closes | index($i.number))] | first) as $pr
    | ([.labels.nodes[].name]) as $labels
    | { n: .number, title,
        state: (if .issueDependenciesSummary.blockedBy > 0 or ($labels | index("needs-founder")) then "blocked"
                elif $pr or ($status.l // "" | startswith("STATUS review-ready")) then "review"
                elif $owner then "doing"
                elif ($labels | index($ready)) then "ready"
                else "backlog" end),
        owner: ($owner.key // null),
        since: ($lines | last | .at // null),
        last: ($lines | last | .l // null),
        pr: ($pr.pr // null),
        ask: (if ($labels | index("needs-founder")) then ($ask.l // null) else null end) } ]
  | if $active == 1
    then (.[] | select(.state == "doing" or .state == "review" or .state == "blocked")),
         {counts: (group_by(.state) | map({key: .[0].state, value: length}) | from_entries)}
    else .[] end'
