#!/usr/bin/env bash
# Check both the revision and tracked state, including staged changes (#3428).
set -euo pipefail
head="$(git rev-parse HEAD)"
changes="$(git status --porcelain=v1 --untracked-files=no --ignore-submodules=none)"
if [[ "$head" != "${GITHUB_SHA:?}" || -n "$changes" ]]; then
  echo "Test checkout changed: expected $GITHUB_SHA, found $head" >&2
  if [[ -n "$changes" ]]; then printf '%s\n' "$changes" >&2; fi
  exit 1
fi
echo "Test checkout clean: HEAD=$head, no tracked changes"
