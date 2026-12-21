#!/usr/bin/env bash
# Offline tests for board.sh: crafted issues in, expected state/owner out. Run: bash board_test.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
c() { printf '{"createdAt":"2026-12-21T10:00:%02dZ","body":"%s"}' "$1" "$2"; }
issue() { # n labels blockedBy comments...
  local n=$1 labels=$2 blk=$3; shift 3
  local cs; cs=$(IFS=,; echo "$*")
  printf '{"number":%s,"title":"t%s","labels":{"nodes":[%s]},"issueDependenciesSummary":{"blockedBy":%s},"comments":{"nodes":[%s]}}\n' \
    "$n" "$n" "$labels" "$blk" "$cs"
}
R='{"name":"ready-for-agent"}'; F='{"name":"needs-founder"}'
{
  echo '['
  issue 1 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'CLAIM worker-2 branch=b worktree=/y')" "$(c 9 'RELEASE worker-2 reason=lost-race')"; echo ,
  issue 2 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'STATUS review-ready | done: x | next: merge | evidence: PR #200')" "$(c 9 'RELEASE worker-1 reason=handed-back')"; echo ,
  issue 3 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'STATUS implementer-done | done: x | next: reviewer | evidence: PR #300')"; echo ,
  issue 4 "$R,$F" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'ASK which? | options: a / b | recommend: a | default: a at 18:00')" "$(c 9 'STATUS blocked | done: x | next: answer | evidence: none')"; echo ,
  issue 5 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'AGREE worker-2 keep the codec signature')"; echo ,
  issue 6 "$R" 0 "$(c 0 'STATUS of this bug: still reproduces')"; echo ,
  issue 7 "$R" 0 "$(c 0 'note\nCLAIM worker-1')" "$(c 5 'I will CLAIM this')"; echo ,
  issue 8 "$R" 1; echo ,
  issue 9 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x\r\nmore')"; echo ,
  issue 10 "" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'RELEASE worker-1 reason=stale')"; echo ,
  issue 11 "$R" 0 "$(c 0 'CLAIM this one after #12 lands, please')"; echo ,
  issue 12 "$R" 0 "$(c 0 'CLAIM worker-2 branch=b worktree=/y')" "$(c 0 'CLAIM worker-1 branch=a worktree=/x')"; echo ,
  issue 13 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 1 'STATUS review-ready | done: x | next: merge | evidence: PR #200')" "$(c 2 'RELEASE worker-1 reason=handed-back')" "$(c 3 'STATUS returned | done: lead check | next: add the compat run | evidence: comment')"; echo ,
  issue 14 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 1 'STATUS implementer-done | done: x | next: reviewer | evidence: PR #260')" "$(c 2 'RELEASE worker-1 reason=stale')"; echo ,
  issue 15 "" 0; echo ,
  issue 16 "$R" 0 "$(c 0 'CLAIM worker-3 branch=x worktree=/p but only after lunch')"; echo ,
  issue 17 '{"name":"todo"}' 0; echo ,
  issue 18 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 1 'STATUS implementer-done | done: added evidence: capture | next: reviewer | evidence: PR #9')" "$(c 7 'AGREE worker-2 keep the codec signature')"; echo ,
  issue 19 "$R" 0 "$(c 0 'ASK which? | options: a / b | recommend: a | default: a')"
  echo ']'
} > "$tmp/issues.json"
echo '[{"pr":300,"closes":[3]},{"pr":200,"closes":[]},{"pr":260,"closes":[14]},{"pr":150,"closes":[15]}]' > "$tmp/prs.json"
out=$("$here/board.sh" --from "$tmp/issues.json" --prs "$tmp/prs.json")
fail=0
expect() { # n state owner [note]
  local got; got=$(jq -r --argjson n "$1" 'select(.n == $n) | "\(.state) \(.owner)"' <<<"$out")
  if [ "$got" = "$2 $3" ]; then echo "ok   #$1 $got  ($4)"; else echo "FAIL #$1 got '$got' want '$2 $3'  ($4)"; fail=1; fi
}
field() { # n jq-field want note
  local got; got=$(jq -r --argjson n "$1" "select(.n == \$n) | .$2" <<<"$out")
  if [ "$got" = "$3" ]; then echo "ok   #$1 $2=$got  ($4)"; else echo "FAIL #$1 $2 got '$got' want '$3'  ($4)"; fail=1; fi
}
expect 1 doing worker-1 "lost-race RELEASE keeps the winner's claim"
expect 2 review null "review-ready hand-back with a Refs-only PR stays in review"
expect 3 review worker-1 "PR closes the issue: review, still owned"
expect 4 blocked worker-1 "needs-founder blocks even after a later STATUS"
expect 5 doing worker-1 "AGREE records, does not change state"
expect 6 ready null "prose starting with STATUS is not a board line"
expect 7 ready null "a board word on a later line or mid-sentence is not a board line"
expect 8 blocked null "open blocker"
expect 9 doing worker-1 "CRLF stripped"
expect 10 backlog null "released by its owner, no ready label"
field 10 assignable true "a released team ticket without the ready label is still assignable"
expect 11 ready null "prose starting with CLAIM is not a claim"
expect 16 ready null "a CLAIM with trailing prose is not a claim"
expect 12 doing worker-2 "two live claims at the same second: the earlier comment owns"
field 13 assignable true "a sent-back review-ready ticket is assignable again"
expect 13 ready null "sent back with a Refs-only PR: ready"
field 14 assignable true "a review ticket whose owner was reclaimed is assignable"
field 15 assignable false "a PR from outside the team is never assignable"
field 15 wip false "a PR from outside the team does not count toward WIP"
field 2 wip true "a handed-back ticket awaiting merge counts toward WIP"
field 6 last null "STATUS prose is not a board line"
field 7 last null "a board word on a later line is not a board line"
field 2 evidence "PR #200" "evidence comes from the newest STATUS"
field 18 evidence "PR #9" "evidence is the evidence field, not an earlier mention"
field 18 since "2026-12-21T10:00:07Z" "an AGREE line resets since"
field 3 since "2026-12-21T10:00:05Z" "since is the newest board line"
field 19 ask null "no needs-founder label: no ask"
field 19 state ready "an ASK without the label does not block"
ask=$(jq -r 'select(.n == 4) | .ask' <<<"$out")
case "$ask" in "ASK which?"*) echo "ok   #4 ask text carried";; *) echo "FAIL #4 ask='$ask'"; fail=1;; esac
last9=$(jq -r 'select(.n == 9) | .last' <<<"$out")
[ "$last9" = "CLAIM worker-1 branch=a worktree=/x" ] && echo "ok   #9 last has no CR" || { echo "FAIL #9 last='$last9'"; fail=1; }
active=$("$here/board.sh" --active --from "$tmp/issues.json" --prs "$tmp/prs.json" | tail -1)
[ "$active" = '{"counts":{"backlog":2,"blocked":2,"doing":5,"ready":6,"review":4},"wip":8,"assignable":8}' ] && echo "ok   --active counts" || { echo "FAIL --active $active"; fail=1; }
todo=$("$here/board.sh" --ready todo --from "$tmp/issues.json" --prs "$tmp/prs.json" | jq -r 'select(.n == 17) | .state')
[ "$todo" = ready ] && echo "ok   --ready LABEL takes effect" || { echo "FAIL --ready todo gave '$todo'"; fail=1; }
rows=$("$here/board.sh" --active --from "$tmp/issues.json" --prs "$tmp/prs.json" | jq -sc '[.[] | .n // empty] | sort')
[ "$rows" = '[1,2,3,4,5,8,9,10,12,13,14,15,18,19]' ] && echo "ok   --active rows" || { echo "FAIL --active rows $rows"; fail=1; }
next=$("$here/board.sh" --assignable --from "$tmp/issues.json" --prs "$tmp/prs.json" | jq -sc '[.[].n]')
[ "$next" = '[10,13,14,19,6,7,11,16]' ] && echo "ok   --assignable: team tickets first, then by number" || { echo "FAIL --assignable $next"; fail=1; }
"$here/board.sh" --ready >/dev/null 2>&1 && rc=0 || rc=$?
[ "$rc" = 2 ] && echo "ok   --ready without a value exits 2" || { echo "FAIL --ready without a value rc=$rc"; fail=1; }
exit $fail
