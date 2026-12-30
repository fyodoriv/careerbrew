#!/usr/bin/env bash
# Step 4 of careerbrew-work-plan. US-127 supplies a synthetic gate and tools.
set -euo pipefail

stop() { printf '%s\n' "$1" >&2; exit 1; }
[[ $# == 1 && $1 =~ ^[1-9][0-9]*$ ]] || stop "Supply one pull request number."
pr=$1
if [[ ${CAREERBREW_MERGE_TEST:-} != 1 || -z ${G:-} ]]; then
  G="$HOME/apps/tooling/agentbrew/revamp/pr-review.mjs"
fi

repo=$(gh repo view --json nameWithOwner --jq .nameWithOwner) &&
  [[ $repo =~ ^[a-zA-Z0-9-]+/careerbrew$ ]] || stop "Cannot confirm the careerbrew repository."

# A successful listing omits the default worker setting.
config=$(careerbrew config show) || stop "Cannot read the merge setting."
awk 'NF >= 2 { rows++ }
     $1 == "work_plan_merge" && ($2 != "worker" || ++seen > 1) { exit 1 }
     END { if (!rows) exit 1 }' <<<"$config" ||
  stop "Cannot confirm worker merging from work_plan_merge, so leave it to the coordinator."

me=$(node "$G" session) && [[ $me =~ ^[0-9a-f]{12}$ ]] || stop "Missing worker session ID."
info=$(gh pr view "$pr" --repo "$repo" --json body,headRefOid,files,changedFiles) || stop "Cannot read the pull request."
jq -e --arg author "Author session: $me" '
    [.body | split("\n")[] | rtrimstr("\r") | select(startswith("Author session:"))] == [$author]
  ' <<<"$info" >/dev/null || stop "The PR needs one Author session line for this worker."

sha=$(node "$G" ready "$repo" "$pr") || stop "The shared review gate refused the merge."
[[ $sha =~ ^[0-9a-f]{40}$ ]] || stop "The review gate did not return a full commit ID."
jq -e --arg sha "$sha" '.headRefOid == $sha' <<<"$info" >/dev/null ||
  stop "The PR head changed during review."

gh api "repos/$repo/commits/$sha/check-runs?per_page=100" --paginate --slurp |
  jq -e --arg sha "$sha" '
    [.[].check_runs[] | select(.name == "local-gate")] |
    length > 0 and all(.head_sha == $sha and .conclusion == "success")
  ' >/dev/null || stop "Missing a green local-gate on the reviewed commit."

for hold in 2869 2873; do
  gh pr view "$hold" --repo "$repo" --json state,isDraft |
    jq -e '.state == "CLOSED" or .state == "MERGED" or (.state == "OPEN" and .isDraft == true)' >/dev/null ||
    stop "Cannot confirm that #$hold is closed or still a draft."
done

# A partial file list cannot rule out a registry edit.
jq -e '(.files | length) == .changedFiles and all(.files[]; .path | type == "string")' <<<"$info" >/dev/null ||
  stop "Cannot read the complete list of changed files."
registry_changed=$(jq 'any(.files[]; .path == "crates/cbcli/registry/registry.json")' <<<"$info") ||
  stop "Cannot determine whether the registry changed."
if [[ $registry_changed == true ]]; then
  gh api "repos/$repo/compare/main...$sha" | jq -e '.behind_by == 0' >/dev/null ||
    stop "Registry changes need the latest main in the reviewed commit."
elif [[ $registry_changed != false ]]; then
  stop "Missing a valid registry comparison."
fi
gh pr merge "$pr" --repo "$repo" --merge --match-head-commit "$sha"
