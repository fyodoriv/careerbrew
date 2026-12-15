#!/usr/bin/env bash
# Local gate: an optional full gate of one pull request on the owner's Mac (issue #885).
# It is not the merge check: the hosted `local-gate` check is (docs/ci.md). This posts
# its own `mac-gate` status, so a Mac result shows before the merge without a hosted Mac.
#   scripts/local-gate.sh [--no-post] <pr>
#
# 1. Read the PR with gh. Refuse it (exit 2, no status posted) when it is not open,
#    comes from a fork, or its head moved while it was read.
# 2. In a new scratch worktree, merge the PR head into its base branch, as GitHub's
#    merge ref does. A conflict posts `failure` ("conflicts with <base>").
# 3. Post `pending`, then run scripts/setup.sh and the full scripts/check.sh there,
#    through heavy-run (the Mac-wide queue).
# 4. Post `success` or `failure` on the head sha, context `mac-gate`. The
#    description holds the gate's summary line (a step name, never a log line).
#    If the head moved during the run, the result still goes on the gated sha and
#    the script exits 3: the new head needs its own run.
# 5. Remove the scratch worktree and the fetched ref, also on an error. A run
#    stopped after `pending` (Ctrl-C, a killed session) posts `error`, so no
#    status stays pending.
#
# --no-post runs everything but posts no status. Never pushes or merges.
# Exit: 0 passed, 1 failed, 2 refused, 3 passed or failed but the head moved, 130 stopped.
# The last line is one summary: "local-gate: <verdict>: ...". Logs: .metrics/local-gate/<stamp>/.
# Settings (env): LOCAL_GATE_REMOTE (origin), LOCAL_GATE_CONTEXT (mac-gate),
# LOCAL_GATE_SCRATCH (the folder that holds the scratch worktree),
# LOCAL_GATE_E2E_PORT (8898, so a worker's own Playwright port never leaks in).
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
# A git hook exports GIT_DIR and friends; git -C <worktree> must not write to this repo.
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)

start_s=$(date +%s)
post=1
pr=""
for a in "$@"; do
  case "$a" in
    --no-post) post=0 ;;
    -h|--help) sed -n '2,23p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *[!0-9]*|'') echo "local-gate: not a PR number: $a" >&2; exit 2 ;;
    *) [ -z "$pr" ] || { echo "local-gate: one PR per run" >&2; exit 2; }; pr="$a" ;;
  esac
done
remote="${LOCAL_GATE_REMOTE:-origin}"
context="${LOCAL_GATE_CONTEXT:-mac-gate}"
logdir=".metrics/local-gate/$(date -u +%Y%m%dT%H%M%SZ)-$$"
mkdir -p "$logdir"
summary() { echo "local-gate: $1 ($(( $(date +%s) - start_s )) s; logs: $logdir)"; }
[ -n "$pr" ] || { echo "usage: scripts/local-gate.sh [--no-post] <pr>" >&2; summary "refused: no PR"; exit 2; }

if command -v heavy-run >/dev/null 2>&1; then heavy=(heavy-run); else
  echo "local-gate: heavy-run is not on PATH, so the gate runs without the Mac-wide queue" >&2; heavy=()
fi
export CAREERBREW_E2E_PORT="${LOCAL_GATE_E2E_PORT:-8898}"
git_s=(git -c user.name=local-gate -c user.email=local-gate@localhost -c commit.gpgsign=false -c core.hooksPath=/dev/null)

# --- 1. Read the PR; refuse what may not gate --------------------------------------
if ! gh pr view "$pr" --json number,state,isCrossRepository,baseRefName,headRefOid,url > "$logdir/pr.json" 2> "$logdir/pr.err"; then
  summary "refused: could not read PR #$pr with gh"; exit 2
fi
# Lines: state, fork, base, head sha, OWNER/REPO (from the PR url).
info="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d["state"]); print(str(d["isCrossRepository"]).lower()); print(d["baseRefName"]); print(d["headRefOid"]); print("/".join(d["url"].split("/")[3:5]))' "$logdir/pr.json")" \
  || { summary "refused: could not parse PR #$pr"; exit 2; }
state="$(sed -n 1p <<< "$info")"; fork="$(sed -n 2p <<< "$info")"; base="$(sed -n 3p <<< "$info")"
sha="$(sed -n 4p <<< "$info")"; slug="$(sed -n 5p <<< "$info")"
[ "$fork" = false ] || { summary "refused: #$pr comes from a fork; its code never runs on this machine"; exit 2; }
[ "$state" = OPEN ] || { summary "refused: #$pr is $state"; exit 2; }
case "$sha" in *[!0-9a-f]*|'') summary "refused: #$pr has no head sha"; exit 2 ;; esac
case "$base" in *[!A-Za-z0-9._/-]*|''|-*) summary "refused: #$pr has an unexpected base branch name"; exit 2 ;; esac

# post_status <state> <description>: the commit status on the gated head sha.
post_status() {
  [ "$post" = 1 ] || { echo "local-gate: not posted (--no-post): $1 $2" >> "$logdir/status.log"; return 0; }
  gh api -X POST "repos/$slug/statuses/$sha" -f state="$1" -f context="$context" -f description="${2:0:140}" >> "$logdir/status.log" 2>&1 \
    || { echo "local-gate: could not post the $1 status on $sha" >&2; return 1; }
}

# --- 2. Scratch worktree: base + PR head ------------------------------------------
ref="refs/local-gate/pr-$pr-$$"
main_root="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
scratch="${LOCAL_GATE_SCRATCH:-$main_root/../wt.noindex}"
wt="$scratch/cb-local-gate-$pr-$$"
status_open=0  # 1 while `pending` is the last status posted
# shellcheck disable=SC2329  # the EXIT trap runs it
cleanup() {
  [ "$status_open" = 0 ] || post_status error "stopped before the gate finished: run it again" || true
  [ ! -e "$wt" ] || git worktree remove --force "$wt" >> "$logdir/worktree.log" 2>&1 || rm -rf "$wt"
  git worktree prune >> "$logdir/worktree.log" 2>&1
  git update-ref -d "$ref" >> "$logdir/worktree.log" 2>&1
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP

git fetch -q "$remote" "$base" 2>> "$logdir/fetch.log" || { summary "refused: git fetch $remote $base failed"; exit 2; }
base_sha="$(git rev-parse FETCH_HEAD)"
git fetch -q "$remote" "+refs/pull/$pr/head:$ref" 2>> "$logdir/fetch.log" || { summary "refused: could not fetch PR #$pr"; exit 2; }
got="$(git rev-parse "$ref")"
[ "$got" = "$sha" ] || { summary "refused: #$pr head moved while reading it ($got, gh said $sha)"; exit 2; }
mkdir -p "$scratch"
git worktree add -q --detach "$wt" "$base_sha" > "$logdir/worktree.log" 2>&1 || { summary "refused: could not add the scratch worktree $wt"; exit 2; }

short="${base_sha:0:8}"
if ! "${git_s[@]}" -C "$wt" merge -q --no-ff --no-edit -m "local-gate: PR #$pr" "$sha" > "$logdir/merge.log" 2>&1; then
  if [ -z "$(git -C "$wt" ls-files -u)" ]; then
    summary "refused: could not merge #$pr into $base, and not because of a conflict ($logdir/merge.log)"; exit 2
  fi
  post_status failure "conflicts with $base at $short: merge $base into the branch"
  summary "failed: #$pr conflicts with $base at $short"; exit 1
fi

# --- 3. The full gate --------------------------------------------------------------
post_status pending "full gate running on $base $short + this head" && status_open=1
gate_log="$logdir/gate.log"
echo "local-gate: full gate on $base $short + #$pr ${sha:0:8} ($gate_log)" >&2
verdict=failure line=""
if ! (cd "$wt" && scripts/setup.sh) > "$logdir/setup.log" 2>&1; then
  line="scripts/setup.sh failed"
elif (cd "$wt" && ${heavy[@]+"${heavy[@]}"} scripts/check.sh) > "$gate_log" 2>&1; then
  verdict=success
fi
# Only check.sh's own fixed lines reach GitHub: a step name, never a test's output.
if [ -z "$line" ]; then
  line="$(grep -E "^check\.sh: (step '[a-z0-9-]+' failed|full gate passed)$" "$gate_log" 2>/dev/null | tail -1)"
  line="${line#check.sh: }"
fi
[ -n "$line" ] || line="gate failed before a step line"
# A passing exit needs check.sh's own pass line, and a pass line needs a passing exit.
[ "$verdict" != success ] || [ "$line" = "full gate passed" ] || { verdict=failure; line="gate exited 0 without its pass line"; }
[ "$verdict" = success ] || [ "$line" != "full gate passed" ] || line="gate failed after its pass line"
minutes=$(( ($(date +%s) - start_s + 59) / 60 ))

# --- 4. Post the result on the gated sha -------------------------------------------
posted=1
post_status "$verdict" "$line on $base $short + this head, $minutes min" || posted=0
status_open=0
now="$(gh pr view "$pr" --json headRefOid --jq .headRefOid 2>> "$logdir/pr.err")"
moved=""
[ -z "$now" ] || [ "$now" = "$sha" ] || moved="; the head moved to ${now:0:8} during the run, so run the gate again"
note=""
[ "$posted" = 1 ] || note="; the status was not posted ($logdir/status.log)"
word=passed; [ "$verdict" = success ] || word=failed
summary "$word: #$pr ${sha:0:8} on $base $short: $line$moved$note"
[ -z "$moved" ] || exit 3
[ "$posted" = 1 ] || exit 1
[ "$verdict" = success ] && exit 0
exit 1
