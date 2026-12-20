#!/bin/bash
# PreToolUse hook (adapted from mattpocock/skills git-guardrails-claude-code, MIT).
# adb2 customisation: feature-branch pushes are allowed (agents open PRs); force pushes,
# pushes to main/master, and destructive local resets are blocked.
INPUT=$(cat)
COMMAND=$(echo "$INPUT" | jq -r '.tool_input.command // empty')
DANGEROUS_PATTERNS=(
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*push[^|;&]*(--force|--force-with-lease|[[:space:]]-f([[:space:]]|$)|[[:space:]]\+)'
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*push[^|;&]*[[:space:]:](main|master)([[:space:]]|$)'
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*reset[^|;&]*--hard'
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*clean[^|;&]*-[a-zA-Z]*f'
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*branch[^|;&]*[[:space:]]-D'
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*checkout[[:space:]]+\.'
  '(^|[;&|(]|[[:space:]])git[[:space:]]+[^|;&]*restore[[:space:]]+\.'
)
for pattern in "${DANGEROUS_PATTERNS[@]}"; do
  if echo "$COMMAND" | grep -qE "$pattern"; then
    echo "BLOCKED: '$COMMAND' matches dangerous git pattern '$pattern'. The user has prevented you from doing this; push a feature branch and open a PR instead." >&2
    exit 2
  fi
done
# a push without an explicit refspec while on main/master pushes main
if echo "$COMMAND" | grep -qE '(^|[;&|(]|[[:space:]])git[[:space:]]+([^|;&]*[[:space:]])?push([[:space:]]+(-u|--set-upstream))?([[:space:]]+[A-Za-z0-9_.-]+)?[[:space:]]*($|[|;&])'; then
  BR=$(git -C "${CLAUDE_PROJECT_DIR:-.}" branch --show-current 2>/dev/null)
  if [ "$BR" = main ] || [ "$BR" = master ]; then
    echo "BLOCKED: '$COMMAND' would push '$BR'. Push a feature branch and open a PR instead." >&2
    exit 2
  fi
fi
exit 0
