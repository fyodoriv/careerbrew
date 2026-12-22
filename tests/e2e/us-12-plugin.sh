#!/usr/bin/env bash
# US-12: install a corporate plugin, use its ladder and policy, remove it cleanly.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
fixture="$(xtask_tool synthetic-fixture)"
ln -s "$fixture" "$SCRATCH/bin/careerbrew-fixture-tickets"
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-acme"
expect "$(cb plugin add "$SCRATCH/plugin-acme")" "added plugin acme 1.0.0 (plugin:acme), exec_allowed=False" "add"
if out="$(cb plugin update acme v2 2>&1)"; then fail "unsigned install accepted a release update"; fi
expect "$out" "install it with --signer first" "update requires a signed install"
out="$(cb plugin list)"
expect "$out" "acme" "listed"
expect "$out" '"allowed_routes": ["local"]' "policy merged"
expect "$(cb ladder list)" "acme-eng" "plugin ladder available"
expect "$(cb plugin verify)" "ok  acme" "verify clean"
echo tamper >> "$CAREERBREW_HOME/plugins/acme/rules.md"
out="$(cb plugin verify || true)"
expect "$out" "TAMPERED  acme" "error case: tamper detected"
cb plugin add "$SCRATCH/plugin-acme" --allow-exec >/dev/null
expect "$(cb work collect)" "1 new" "exec-allowed command source"
expect "$(cb plugin remove acme --purge-data)" "purged 1 record(s)" "remove purges plugin data"
refute "$(cb ladder list)" "acme-eng" "ladder gone after remove"
[ ! -d "$CAREERBREW_HOME/plugins/acme" ] || fail "plugin files removed"
mkdir "$SCRATCH/example-schedules"
cat > "$SCRATCH/example-schedules/careerbrew-plugin.yaml" <<'YAML'
name: example-schedules
version: '1'
team_settings: teams.yaml
YAML
cat > "$SCRATCH/example-schedules/teams.yaml" <<'YAML'
team-a: {work_start: '08:00'}
team-b: {work_start: '10:00'}
YAML
cb plugin add "$SCRATCH/example-schedules" >/dev/null
cb settings team team-a >/dev/null
expect "$(cb config show)" "08:00" "team schedule applies"
cb config set work_start 07:30 >/dev/null
cb settings team team-b >/dev/null
expect "$(cb config show)" "07:30" "personal override survives team switch"
cb config unset work_start >/dev/null
expect "$(cb config show)" "10:00" "unset inherits the active team's start"
echo "ok US-12 plugin"
