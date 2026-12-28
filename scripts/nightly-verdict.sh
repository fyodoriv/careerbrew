#!/usr/bin/env bash
# The last step of the Mac night (macos-nightly.yml): say why it failed (#2191).
# Reads the matrix results in FULL and REPEATS, and the jobs of this run with gh.
set -euo pipefail

if [ "$FULL" = success ] && [ "$REPEATS" = success ]; then
  echo "Every part passed."
  exit 0
fi

# A job that GitHub found no runner for has runner id 0. This job is left out.
# shellcheck disable=SC2016
program='
  [.jobs[]
    | select(.name | startswith("nightly ") | not)
    | select(.conclusion | IN("failure", "cancelled", "timed_out"))
    | {part: (.name | sub(" \\(macos-15\\).*$"; "")), ran: ((.runner_id // 0) > 0)}]
  | [(map(select(.ran) | .part) | select(length > 0) | "A part failed: \(join(", "))."),
     (map(select(.ran | not) | .part) | select(length > 0) | "No free Mac: \(join(", ")) never started.")]
  | .[]'

lines="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/attempts/$GITHUB_RUN_ATTEMPT/jobs?per_page=100" |
  jq -r "$program")" || lines=""
echo "${lines:-A part did not pass (matrix: $FULL, transport repeat: $REPEATS), and the job list does not say which.}"
exit 1
