#!/usr/bin/env bash
# Get the guides of the AI engineering reading course, at their pinned commits.
# Safe to run again. Needs git and network; needs no secret.
# Usage: knowledge/curricula/ai-engineering/start.sh <folder>
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
if [[ $# -ne 1 || "$1" == -* ]]; then
  echo "Usage: $0 <folder for the guides>" >&2
  exit 2
fi
mkdir -p "$1"
dest="$(cd "$1" && pwd)"

list="$(awk '
  $1 == "-" && $2 == "name:" { name = $3 }
  $1 == "repo:" { repo = $2 }
  $1 == "commit:" { print name, repo, $2 }
' "$here/guides.yaml")"

# Never change a folder this script did not make: look at all of them first.
while read -r name repo commit; do
  dir="$dest/$name"
  [[ -e "$dir" || -L "$dir" ]] || continue
  [[ -d "$dir" && -z "$(ls -A "$dir")" ]] && continue
  [[ -d "$dir/.git" && "$(git -C "$dir" config --get remote.origin.url)" == "https://github.com/$repo.git" ]] && continue
  echo "Not changed: $dir holds something else. Move it or pick another folder." >&2
  exit 1
done <<<"$list"

repos=()
while read -r name repo commit; do
  dir="$dest/$name"
  if [[ "$(git -C "$dir" rev-parse -q --verify HEAD 2>/dev/null || true)" == "$commit" && -d "$dir/.git" ]]; then
    echo "$name: already at ${commit:0:12}"
  else
    echo "$name: fetching ${commit:0:12}"
    [[ -d "$dir/.git" ]] || git init -q "$dir"
    git -C "$dir" config --get remote.origin.url >/dev/null || git -C "$dir" remote add origin "https://github.com/$repo.git"
    # Translations, pictures and video are most of the size and no concept cites them.
    git -C "$dir" sparse-checkout set --no-cone '/*' '!translations/' '!translated_images/' \
      '!*.png' '!*.jpg' '!*.jpeg' '!*.gif' '!*.webp' '!*.mp4' '!*.pdf' '!*.pptx' '!*.zip'
    GIT_LFS_SKIP_SMUDGE=1 git -C "$dir" fetch -q --depth 1 --filter=blob:none origin "$commit"
    GIT_LFS_SKIP_SMUDGE=1 git -C "$dir" checkout -q --detach "$commit"
  fi
  repos+=(--repo "$dir")
done <<<"$list"

echo
echo "Next, from the careerbrew repo:"
printf '  careerbrew learn start ai-engineering'
printf ' %q' "${repos[@]}"
printf '\n  careerbrew learn concepts ai-engineering %q\n' "$here/concepts.yaml"
echo "Do not add --consume to the second line: it would delete the course file."
