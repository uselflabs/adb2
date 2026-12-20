#!/usr/bin/env bash
# Regression test for .claude/hooks/block-dangerous-git.sh.
# The "bare push" cases are evaluated as if on main, by pointing the hook at a temp repo on main.
# Cases live in tools/git-hook-cases.txt ("<expected exit> <command>"), so this script's own
# command line never contains a dangerous pattern (the hook inspects the whole Bash command).
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
H=$ROOT/.claude/hooks/block-dangerous-git.sh
MAINREPO=$(mktemp -d); git -C "$MAINREPO" init -q -b main
fail=0; n=0
while IFS= read -r line; do
  case $line in ''|'#'*) continue;; esac
  want=${line%% *}; cmd=${line#* }; n=$((n+1))
  got=$(jq -n --arg c "$cmd" '{tool_input:{command:$c}}' | CLAUDE_PROJECT_DIR=$MAINREPO "$H" 2>/dev/null; echo $?)
  if [ "$got" = "$want" ]; then echo "ok   $want <- $cmd"; else echo "FAIL want $want got $got <- $cmd"; fail=1; fi
done < "$ROOT/tools/git-hook-cases.txt"
rm -rf "$MAINREPO"
echo "$n cases, $([ $fail = 0 ] && echo all passed || echo FAILURES)"; exit $fail
