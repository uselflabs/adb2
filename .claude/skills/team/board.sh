#!/usr/bin/env bash
# Print the team board for the GitHub repo of the current directory, one JSON line per open issue:
#   {n, title, state, team, owner, stage, since, last, pr, evidence, ask, assignable, wip}
#   team: the issue has board lines. owner: the earliest live CLAIM in comment order. stage: the newest
#   STATUS's stage word. assignable: no owner, and ready, or a team ticket (board lines) that is backlog, or in
#   review but not review-ready (sent back, orphaned or reclaimed, label or not). wip: a team ticket a worker holds or the lead has yet to merge.
# Usage: board.sh [--active | --assignable] [--ready LABEL] [--from ISSUES.json --prs PRS.json]
#   default ready label: ready-for-agent. --from/--prs read GraphQL issue nodes and PR rows from files
#   instead of GitHub (board_test.sh uses them).
#   --active: doing/review/blocked tickets plus assignable team tickets, then one
#             {"counts":{...},"wip":N,"assignable":N} line. Use it on every lead tick.
#   --assignable: every assignable ticket, team ones first, then by number. Use it when filling workers.
# State is derived, never stored (SKILL.md, "The board is the only record"):
#   blocked  an open blocker, or the needs-founder label
#   review   an open PR that closes the issue, or the newest STATUS is "review-ready"
#   doing    a live claim: a CLAIM whose author has not posted a RELEASE since
#   ready    the ready label
#   backlog  anything else
# Board lines are read only from a comment's first line, in their exact SKILL.md form, from the newest 100 comments.
set -euo pipefail
ACTIVE=0
READY=ready-for-agent
FROM=""
PRS_FILE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --active) ACTIVE=1 ;;
    --assignable) ACTIVE=2 ;;
    --ready|--from|--prs)
      [ $# -ge 2 ] || { echo "board.sh: $1 needs a value" >&2; exit 2; }
      case "$1" in --ready) READY="$2" ;; --from) FROM="$2" ;; --prs) PRS_FILE="$2" ;; esac
      shift ;;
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
    | [ .comments.nodes | to_entries[]
        | {k: .key, at: .value.createdAt, l: (.value.body | split("\n")[0] | sub("\r$"; ""))}
        | select(.l | test("^CLAIM \\S+ branch=\\S+ worktree=\\S+$|^RELEASE \\S+ reason=\\S+$|^STATUS \\S+ \\| |^ASK .+ \\| |^AGREE \\S+ \\S"))
        | . + {word: (.l | split(" ")[0]), who: (.l | split(" ")[1])} ] as $lines
    | (reduce $lines[] as $x ({};
         if $x.word == "CLAIM" then (if has($x.who) then . else .[$x.who] = $x.k end)
         elif $x.word == "RELEASE" then del(.[$x.who])
         else . end)) as $live
    | ($live | to_entries | sort_by(.value) | first) as $owner
    | ([$lines[] | select(.word == "STATUS")] | last) as $status
    | ($status.l // "" | split(" ")[1] // null) as $stage
    | ([$lines[] | select(.word == "ASK")] | last) as $ask
    | ([$prs[] | select(.closes | index($i.number))] | first) as $pr
    | ([.labels.nodes[].name]) as $labels
    | ($lines | length > 0) as $team
    | (if .issueDependenciesSummary.blockedBy > 0 or ($labels | index("needs-founder")) then "blocked"
       elif $pr or $stage == "review-ready" then "review"
       elif $owner then "doing"
       elif ($labels | index($ready)) then "ready"
       else "backlog" end) as $state
    | { n: .number, title, state: $state, team: $team, labels: $labels,
        owner: ($owner.key // null),
        stage: $stage,
        since: ($lines | last | .at // null),
        last: ($lines | last | .l // null),
        pr: ($pr.pr // null),
        evidence: ($status.l // "" | capture("\\| evidence: (?<e>.*)$").e // null),
        ask: (if ($labels | index("needs-founder")) then ($ask.l // null) else null end),
        assignable: ($owner == null and ($state == "ready"
                     or ($team and $state == "backlog")
                     or ($team and $state == "review" and $stage != "review-ready"))),
        wip: ($team and ($state == "doing" or $state == "review" or $state == "blocked")
              and ($owner != null or $stage == "review-ready")) } ]
  | if $active == 2
    then (map(select(.assignable)) | sort_by((.team | not), .n) | .[])
    elif $active == 1
    then (.[] | select(.state == "doing" or .state == "review" or .state == "blocked" or (.team and .assignable))),
         {counts: (group_by(.state) | map({key: .[0].state, value: length}) | from_entries),
          wip: (map(select(.wip)) | length),
          assignable: (map(select(.assignable)) | length)}
    else .[] end'
