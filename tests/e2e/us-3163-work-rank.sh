#!/usr/bin/env bash
# US-3163: plan from a caller snapshot without starting workers.
source "$(dirname "$0")/lib.sh"
native_build || fail "careerbrew-native did not build"
export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"
cb init >/dev/null
# Setup and ranking both use --started. Only work rank owns launch reservations.
jq -e '
  ([.rows[] | select(any(.args[]; .flag == "--reserve")) | .name] == ["work.rank"]) and
  ([.rows[] | select(.name == "telemetry.record-install") | .args[].name] == ["started","ok"]) and
  any(.rows[]; .name == "actions")
' "$ROOT/crates/cbcli/registry/registry.json" >/dev/null
mkdir -p "$CAREERBREW_HOME/work"
printf 'project_priority: [sample]\n' > "$CAREERBREW_HOME/settings.yaml"
printf 'projects:\n  sample: {kind: goal, goal: example}\n' > "$CAREERBREW_HOME/work/ranking.yaml"
printf '%s\n' '[{"project":"sample","tasks":[{"number":1},{"number":2,"goal_link":"example"},{"number":3,"urgent":true},{"number":4,"blocked":true},{"number":5}]}]' > "$SCRATCH/tasks"
cb work rank --tasks "$SCRATCH/tasks" --json | jq -e '([.tasks[].number] == [3,2,1]) and .tasks[2].kind == "upkeep"' >/dev/null
cb work label --project sample --number 1 --kind goal --worker cheap >/dev/null
cb work label --screen < "$SCRATCH/tasks" >/dev/null
cb work rank --tasks "$SCRATCH/tasks" --json | jq -e '.tasks[1] | .number == 1 and .kind == "goal" and .worker == "cheap"' >/dev/null
printf 'project_priority: []\n' > "$CAREERBREW_HOME/settings.yaml"
cb work rank --json < "$SCRATCH/tasks" | jq -e '.tasks == [] and .notice == "project_priority is empty: every project is excluded" and .warnings == []' >/dev/null
printf 'project_priority: [sample]\n' > "$CAREERBREW_HOME/settings.yaml"
printf '[{"project":"sample","tasks":[]}]\n' | cb work rank --json | jq -e '.tasks == [] and (.notice | contains("empty"))' >/dev/null
printf '%s\n' '[{"project":"sample","tasks":[{"number":6,"goal_link":"example"}]}]' > "$SCRATCH/next"
failed=$(cb work rank --tasks "$SCRATCH/next" --reserve 'sample#6' --json | jq -r .handle)
cb work rank --release 'sample#6' --handle "$failed" --json | jq -e '.released' >/dev/null
handle=$(cb work rank --tasks "$SCRATCH/next" --reserve 'sample#6' --json | jq -r .handle)
cb work rank --started 'sample#6' --handle "$handle" --json | jq -e '.recorded and .kind == "goal"' >/dev/null
cb work rank --started 'sample#6' --handle "$handle" --json | jq -e '.recorded == false' >/dev/null
cb work rank --finished 'sample#6' --json | jq -e '.recorded and .finished != null' >/dev/null
echo "PASS us-3163"
