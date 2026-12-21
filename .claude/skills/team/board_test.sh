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
  issue 9 "$R" 0 "$(c 0 'CLAIM worker-1 branch=a\r\nmore')"; echo ,
  issue 10 "" 0 "$(c 0 'CLAIM worker-1 branch=a worktree=/x')" "$(c 5 'RELEASE worker-1 reason=stale')"
  echo ']'
} > "$tmp/issues.json"
echo '[{"pr":300,"closes":[3]},{"pr":200,"closes":[]}]' > "$tmp/prs.json"
out=$("$here/board.sh" --from "$tmp/issues.json" --prs "$tmp/prs.json")
fail=0
expect() { # n state owner
  local got; got=$(jq -r --argjson n "$1" 'select(.n == $n) | "\(.state) \(.owner)"' <<<"$out")
  if [ "$got" = "$2 $3" ]; then echo "ok   #$1 $got  ($4)"; else echo "FAIL #$1 got '$got' want '$2 $3'  ($4)"; fail=1; fi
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
ask=$(jq -r 'select(.n == 4) | .ask' <<<"$out")
case "$ask" in "ASK which?"*) echo "ok   #4 ask text carried";; *) echo "FAIL #4 ask='$ask'"; fail=1;; esac
last9=$(jq -r 'select(.n == 9) | .last' <<<"$out")
[ "$last9" = "CLAIM worker-1 branch=a" ] && echo "ok   #9 last has no CR" || { echo "FAIL #9 last='$last9'"; fail=1; }
active=$("$here/board.sh" --active --from "$tmp/issues.json" --prs "$tmp/prs.json" | tail -1)
[ "$active" = '{"counts":{"backlog":1,"blocked":2,"doing":3,"ready":2,"review":2}}' ] && echo "ok   --active counts" || { echo "FAIL --active $active"; fail=1; }
exit $fail
