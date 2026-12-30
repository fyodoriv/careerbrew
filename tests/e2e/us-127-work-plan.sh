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
expect "$skill" "The owner can set it while you work" "a running worker reads the setting again before it merges"
expect "$skill" "a new chat must start on the new version" "a merge is proved by a new chat"
expect "$skill" "When you cannot leave the sandbox" "a sandbox error never reverts a good merge"
expect "$skill" "--match-head-commit" "a commit pushed after the review is never merged"
expect "$skill" "is a quick run and does not count" "only a full gate on the exact commit counts"

# The merge line itself, run with stand-ins for the gate and for gh: it merges only a change
# whose body names the chat that merges it. `ready` cannot see a missing line.
merge_line="$(grep -oE '`\[ .*me=.*"\$sha"`' <<<"$skill" | tr -d '`')"
expect "$merge_line" "gh pr merge" "the skill holds one merge line"
try_merge() { # <PR body> [repository]; prints "merged" when the line gets as far as the merge
  body="$1" R="${2-owner/careerbrew}" line="${merge_line//<PR>/1}" bash -c '
    careerbrew() { echo "work_plan_merge ${merger:-worker}"; }
    node() { case "$2" in session) echo aaaaaaaaaaaa ;; ready) echo 1234567 ;; esac; }
    gh() { case "$2" in view) printf "%s\n" "$body" ;; merge) echo merged ;; esac; }
    G=gate; eval "$line"' || true
}
expect "$(try_merge $'Text\nAuthor session: aaaaaaaaaaaa')" "merged" "a change that names its author's chat can merge"
refute "$(try_merge 'Text')" "merged" "a change with no author line never merges"
refute "$(try_merge 'Author session: bbbbbbbbbbbb')" "merged" "a change that names another chat never merges"
refute "$(try_merge 'Author session: aaaaaaaaaaaa' owner/agentbrew)" "merged" "a worker never merges in another repository"
refute "$(try_merge 'Author session: aaaaaaaaaaaa' '')" "merged" "a worker never merges when the repository is unknown"

refute "$(merger=coordinator try_merge 'Author session: aaaaaaaaaaaa')" "merged" "coordinator stops a worker before gh pr merge"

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
