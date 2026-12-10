#!/usr/bin/env bash
# US-119: the Indie dashboard. Every personal project at once: users, revenue, open source, license, CI, Rust, the task
# backend, the bet and its deadline, the next goal. Each fact names its source or says why it is unknown, user counts
# and money never reach an agent or the event log, and a corporate machine refuses the page.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-11-19T10:00+00:00"
cb init >/dev/null

repo_git() { # repo_git <repo> <git args>
  git -C "$SCRATCH/apps/$1" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false "${@:2}"
}
for r in alpha beta; do
  mkdir -p "$SCRATCH/apps/$r"
  repo_git "$r" init -q
done
printf '# Tasks\n\n- [ ] one\n- [ ] two\n' >"$SCRATCH/apps/alpha/TASKS.md"
printf 'MIT License\n' >"$SCRATCH/apps/alpha/LICENSE"
printf '[package]\nname = "alpha"\n' >"$SCRATCH/apps/alpha/Cargo.toml"
printf '# Vision\n\n## Goal\n\n- Ship the synthetic paid plan\n' >"$SCRATCH/apps/alpha/VISION.md"
repo_git alpha add -f TASKS.md LICENSE Cargo.toml VISION.md
GIT_AUTHOR_DATE="2026-11-18T10:00+00:00" GIT_COMMITTER_DATE="2026-11-18T10:00+00:00" repo_git alpha commit -q -m "feat: a synthetic feature"
printf 'task_backend: github-issues\n' >"$SCRATCH/apps/beta/Agentfile.yaml"
repo_git beta add -f Agentfile.yaml
GIT_AUTHOR_DATE="2026-11-01T10:00+00:00" GIT_COMMITTER_DATE="2026-11-01T10:00+00:00" repo_git beta commit -q -m "chore: upkeep"
cb config set indie_roots "$SCRATCH/apps" >/dev/null
cb indie scan >/dev/null

# 1. Every project shows, each fact with its source or why it is unknown.
out="$(cb indie dashboard)"
expect "$out" "indie dashboard: 2 project(s)" "every bet is a project on the board"
expect "$out" "license MIT" "the license comes from the LICENSE file without gh"
json="$(cb indie dashboard --json)"
expect "$json" '"value": "tasks-md", "source": "TASKS.md"' "alpha's tasks live in TASKS.md"
expect "$json" '"value": "github-issues", "source": "Agentfile.yaml"' "beta's task backend comes from Agentfile.yaml first"
expect "$json" '"value": "Ship the synthetic paid plan", "source": "VISION.md"' "the next goal comes from VISION.md"
expect "$json" "no source: careerbrew indie bet beta --users-command" "an unknown user count says how to fill it"
expect "$json" '"known": false' "an agent sees only whether a number is known"
event_seen indie.dashboard

# 2. The owner sets the sources; an agent never sees the numbers.
cb indie bet alpha --users-command "echo 4321" --mrr 8765 --deadline 2026-12-31 --goal "CANARYGOAL synthetic" >/dev/null
cb indie income --yes --month 2026-10 --amount 27183 --bet alpha >/dev/null
out="$(cb indie dashboard --refresh)$(cb indie dashboard --json)"
expect "$out" "users set, mrr set, revenue set" "an agent learns only that each number is set"
expect "$out" '"known": true' "the JSON says the numbers are known"
refute "$out$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "4321" "privacy: the user count never leaves"
refute "$out$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "8765" "privacy: MRR never leaves"
refute "$out$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "27183" "privacy: revenue never leaves"
refute "$out" "CANARYGOAL" "privacy: the owner's goal words never reach an agent"

# 3. Bad input is refused and nothing is saved.
expect "$(cb indie bet alpha --deadline "next week" 2>&1 || true)" "--deadline is a date like 2027-03-31" "error case: a deadline must be a date"
expect "$(cb indie bet alpha --mrr-stripe rk_live_synthetic 2>&1 || true)" "keychain:" "error case: a pasted key is refused; only a secret reference"
refute "$(cb indie bet alpha --json)" "rk_live_synthetic" "privacy: a refused key is never saved"

# 4. A corporate machine refuses the page.
cb machine set corporate >/dev/null
expect "$(cb indie dashboard 2>&1 || true)" "corporate" "error case: a corporate machine refuses the Indie dashboard"
echo "PASS us-119-indie-dashboard"
