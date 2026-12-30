#!/usr/bin/env bash
# US-127: `/work plan <plan>` runs only the plan track on a personal machine, and a corporate machine refuses it.
# Synthetic data only: each machine is its own scratch data folder. No worker is launched here.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-09T10:00+00:00"

# 1. A personal machine: `/work plan` runs the plan track alone and loads its skill.
cb init >/dev/null
out="$(CAREERBREW_WORK_ARGS="plan the revamp" cb day run --json)"
expect "$out" '"tracks": [{"id": "plan"' "/work plan on a personal machine runs only the plan track"
expect "$out" "careerbrew-work-plan/SKILL.md" "the plan track loads its skill"
refute "$out" '"id": "indie"' "the asked track runs alone"

# 2. Without the word, the plan track is skipped with why.
out="$(cb day run --json)"
expect "$out" 'runs only when asked: `/work plan <plan>`' "the skipped plan track says how to ask for it"

# 3. A corporate machine refuses it and keeps its own plan.
corp="$SCRATCH/corporate"
mkdir -p "$corp"
: > "$SCRATCH/.corporate.careerbrew-test-owner"  # #1577: test-only switches need the mark
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate --label synthetic >/dev/null
out="$(CAREERBREW_HOME="$corp" CAREERBREW_WORK_ARGS="plan" cb day run --json)"
expect "$out" "personal-only" "/work plan on a corporate machine is refused by careerbrew"
expect "$out" '"tracks": [{"id": "corporate-setup"' "the refused argument keeps the corporate plan"

# 4. The skill keeps the coordinator rules.
skill="$(cat "$ROOT/skills/careerbrew-work-plan/SKILL.md")"
expect "$skill" "--agent kimi" "Kimi launches through Orca directly"
expect "$skill" "orca agent list --json" "a worker counts as started only when Orca shows it working"
expect "$skill" "the worker merges its own PR" "a careerbrew worker merges its own change"
expect "$skill" "only the coordinator merges" "workers never merge in another repo"
expect "$skill" "Author session:" "the change names its author, so the gate can refuse a review of your own work"
expect "$skill" "prints no id" "a worker with no session id leaves the merge to the coordinator"
expect "$skill" "Use this only in the careerbrew repository" "the merge steps stop in another repo"
expect "$skill" "a new chat must start on the new version" "a merge is proved by a new chat"
expect "$skill" "When you cannot leave the sandbox" "a sandbox error never reverts a good merge"
expect "$skill" "scripts/worker-merge.sh" "workers use the guarded merge command"
expect "$skill" "For a new web route, bring in main, go back to line 2 and check main again right before merging" "workers check main manually for web routes"
expect "${skill#*### The coordinator merges}" 'gh pr merge <PR> --repo "$R" --merge --match-head-commit "$sha"' "the coordinator merges only the commit from ready"
expect "$skill" "is a quick run and does not count" "only a full gate on the exact commit counts"

# The worker merge command runs in a subshell with synthetic tools only.
(
  export CALLS="$SCRATCH/merges" SHA=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  export CAREERBREW_MERGE_TEST=1 G=synthetic-gate
  REAL_JQ=$(command -v jq)
  export REAL_JQ
  mkdir "$SCRATCH/merge-bin"
  export PATH="$SCRATCH/merge-bin:$PATH"
  cat > "$SCRATCH/merge-bin/jq" <<'JQ'
#!/bin/bash
if [[ $CASE == registry-error && $* == *registry.json* ]]; then
  echo false
  exit 2
fi
exec "$REAL_JQ" "$@"
JQ
  cat > "$SCRATCH/merge-bin/careerbrew" <<'CONFIG'
#!/bin/bash
[[ "$*" == "config show" ]] || exit 2
case $CASE in
  coordinator) echo 'work_plan_merge coordinator user' ;;
  unreadable) echo 'work_plan_merge worker'; exit 1 ;;
  empty-config) exit 0 ;;
  unknown) echo 'work_plan_merge unknown' ;;
  default) echo 'other_setting enabled' ;;
  *) echo 'work_plan_merge worker user' ;;
esac
CONFIG
  cat > "$SCRATCH/merge-bin/node" <<'NODE'
#!/bin/bash
case "$*" in
  "synthetic-gate session") [[ $CASE == no-session ]] || echo aaaaaaaaaaaa ;;
  "synthetic-gate ready owner/careerbrew 1")
    case $CASE in
      empty) exit 0 ;;
      short) echo aaaaaaa ;;
      failed) echo "$SHA"; exit 1 ;;
      *) echo "$SHA" ;;
    esac ;;
  *) exit 2 ;;
esac
NODE
  cat > "$SCRATCH/merge-bin/gh" <<'GH'
#!/bin/bash
case "$*" in
  "repo view "*)
    case $CASE in
      wrong-repo) echo owner/another ;;
      no-repo) exit 1 ;;
      *) echo owner/careerbrew ;;
    esac ;;
  "pr view 1 "*)
    body='Author session: aaaaaaaaaaaa'
    file=README.md
    case $CASE in
      changed-head) SHA=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb ;;
      missing) body=Text ;;
      duplicate) body='Author session: aaaaaaaaaaaa\nAuthor session: aaaaaaaaaaaa' ;;
      other) body='Author session: bbbbbbbbbbbb' ;;
      stale|current) file=crates/cbcli/registry/registry.json ;;
    esac
    printf '{"body":"%s","files":[{"path":"%s"}],"changedFiles":1,"headRefOid":"%s"}\n' "$body" "$file" "$SHA" ;;
  "pr view 2869 "*|"pr view 2873 "*)
    draft=true
    if [[ $CASE == "hold-$3" ]]; then draft=false; fi
    printf '{"state":"OPEN","isDraft":%s}\n' "$draft" ;;
  "api repos/owner/careerbrew/commits/$SHA/check-runs?"*)
    name=local-gate result=success
    [[ $CASE != wrong-head ]] || SHA=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
    [[ $CASE != red ]] || result=failure
    [[ $CASE != quick ]] || name=local-gate-quick
    printf '[{"check_runs":[{"name":"%s","conclusion":"%s","head_sha":"%s"}]}]\n' "$name" "$result" "$SHA" ;;
  "api repos/owner/careerbrew/compare/main...$SHA")
    if [[ $CASE == current ]]; then echo '{"behind_by":0}'; else echo '{"behind_by":1}'; fi ;;
  "pr merge "*) echo "$*" >> "$CALLS" ;;
  *) exit 2 ;;
esac
GH
  chmod +x "$SCRATCH/merge-bin/"*
  export CASE
  for CASE in coordinator unreadable empty-config unknown wrong-repo no-repo no-session missing duplicate other empty short failed changed-head wrong-head red quick hold-2869 hold-2873 stale registry-error; do
    if "$ROOT/scripts/worker-merge.sh" 1 2>"$SCRATCH/reason"; then fail "$CASE allowed"; fi
    [[ ! -e $CALLS && -s $SCRATCH/reason ]] || fail "$CASE must explain and stop before merge"
  done
  for CASE in worker default current; do
    : > "$CALLS"
    "$ROOT/scripts/worker-merge.sh" 1
    [[ $(wc -l < "$CALLS") -eq 1 && $(cat "$CALLS") == "pr merge 1 --repo owner/careerbrew --merge --match-head-commit $SHA" ]] || fail "$CASE must merge the reviewed head once"
  done
)

# 5. One setting gives merging back to the coordinator, and the day still opens with it.
refute "$(cb config show)" "work_plan_merge" "without the setting the worker merges"
cb config set work_plan_merge coordinator >/dev/null
expect "$(cb config show | awk '$1 == "work_plan_merge" { print $2 }')" "coordinator" "the saved setting is listed"
expect "$(CAREERBREW_WORK_ARGS="plan the revamp" cb day run --json)" '"tracks": [{"id": "plan"' "the plan track still runs with the setting"
cb day check >/dev/null
cb day history >/dev/null
if cb config set work_plan_merge nobody >/dev/null 2>&1; then echo "FAIL: an unknown merger was saved" >&2; exit 1; fi
cb config unset work_plan_merge >/dev/null
refute "$(cb config show)" "work_plan_merge" "unset gives merging back to the worker"

# 6. The receipt.
expect "$skill" "~/.local/state/revamp/workers.tsv" "the coordinator writes the worker receipt that revamp story S25 reads"
expect "$skill" "date\\thost\\ttask\\tstate" "the receipt header is date, host, task, state"
expect "$skill" "the issue id only" "the task column holds an issue id, never a title"

echo "ok US-127"
