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
expect "$skill" "Only the coordinator merges" "workers never merge"
expect "$skill" "~/.local/state/revamp/workers.tsv" "the coordinator writes the worker receipt that revamp story S25 reads"
expect "$skill" "date\\thost\\ttask\\tstate" "the receipt header is date, host, task, state"
expect "$skill" "the issue id only" "the task column holds an issue id, never a title"

echo "ok US-127"
