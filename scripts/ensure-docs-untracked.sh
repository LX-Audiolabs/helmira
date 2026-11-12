#!/usr/bin/env bash
# If docs/ or AGENTS.md were force-added locally, drop them from the index
# without deleting the working-tree files.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

tracked=$(git ls-files -- 'docs' 'docs/**' 'AGENTS.md' '.superpowers' '.superpowers/**' || true)
if [ -z "$tracked" ]; then
  echo "OK: no docs/AGENTS.md/.superpowers paths in the index."
  exit 0
fi

echo "Removing from index (files stay on disk):"
printf '%s\n' "$tracked"
git rm -r --cached -- docs AGENTS.md .superpowers 2>/dev/null || true
# Retry individually for partial trees
while IFS= read -r f; do
  [ -n "$f" ] || continue
  git rm --cached -- "$f" 2>/dev/null || true
done <<< "$tracked"

echo "Done. Commit the index cleanup, then keep using .gitignore."
