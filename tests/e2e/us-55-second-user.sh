#!/usr/bin/env bash
# US-55: a coworker sets themselves up on their own corporate machine with the shared company plugin, in one command.
source "$(dirname "$0")/lib.sh"
# Synthetic names made at runtime: a fixed name in a tracked file would trip the repo-term check.
org="Zq$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n' | tr 0-9 g-p)"  # 8 random letters
owner_email="owner-$org@example.com" peer_email="peer-$org@example.com"
# The owner builds the shared plugin once (as in US-40).
export CAREERBREW_HOME="$SCRATCH/owner"
cb machine set corporate >/dev/null
plug="$SCRATCH/plugins/careerbrew-org"
cb plugin new "$org Corp" --dir "$plug" --connect jira,github --jira-url "https://jira.$org.example.com" --email "$owner_email" --github-user owner --no-prompt >/dev/null
# The company's own level names: in the ladder's level list and in what each competency expects, nowhere else.
ladder="$(ls "$plug"/ladders/*.yaml | head -1)"
awk '
  function rename(line) { gsub(/mid/, "L4", line); gsub(/senior/, "L5", line); gsub(/staff/, "L6", line); return line }
  { indent = match($0, /[^ ]/) - 1 }
  block == "levels" && $0 ~ /^ *- / { print rename($0); next }
  block == "expect" && indent > depth { print rename($0); next }
  { block = "" }
  /^levels:/ { block = "levels"; print rename($0); next }
  /^ +expect:/ { block = "expect"; depth = indent; print rename($0); next }
  { print }
' "$ladder" > "$SCRATCH/ladder.yaml"
mv "$SCRATCH/ladder.yaml" "$ladder"
grep -qE '(- |\[)L5' "$ladder" || fail "the ladder lists the company levels"
grep -qE '(^ +|\{|, )L5: ' "$ladder" || fail "the ladder expects evidence by company level"
manifest="$plug/careerbrew-plugin.yaml"
awk '{ print } /^settings_defaults:$/ { print "  target_level: L5" }' "$manifest" > "$SCRATCH/manifest.yaml"
mv "$SCRATCH/manifest.yaml" "$manifest"
grep -qx '  target_level: L5' "$manifest" || fail "the manifest names the target level"
printf '%s-codename\n%s-internal.example.com\n' "$org" "$org" >> "$plug/sensitive-terms.txt"
git -C "$plug" add -A && git -C "$plug" -c user.name=t -c user.email=t@example.com commit -qm "feat: company plugin"
if grep -rqF "$owner_email" "$plug"; then fail "the owner's email is in the shared plugin"; fi
# A coworker: fresh home, their own repos, one command.
export CAREERBREW_HOME="$SCRATCH/peer"
mkdir -p "$SCRATCH/peer-apps/svc-a" "$SCRATCH/peer-apps/svc-b"
for r in svc-a svc-b; do git -C "$SCRATCH/peer-apps/$r" init -q; done
out="$(cb machine new-user --plugin "$plug" --repos "$SCRATCH/peer-apps" --email "$peer_email" --name "$CANARY_PERSON" --github-user peer 2>&1)" || { printf '%s\n' "$out" >&2; cb report latest >&2; fail "new-user reaches readiness"; }
expect "$out" "2 git repo(s) as evidence sources" "the coworker's repos found"
total="$(printf '%s' "$out" | sed -n 's/.*corporate readiness: \([0-9]*\)\/\([0-9]*\).*/\1 \2/p')"
[ -n "$total" ] && [ "${total% *}" = "${total#* }" ] || { printf '%s\n' "$out" >&2; fail "readiness is N/N (got: $total)"; }
page="$(cb report latest)"  # the run page as text
expect "$page" "Type your jira token in your terminal" "token steps for the coworker"
expect "$page" "-> careerbrew secret set careerbrew.p-" "each with its exact command"
expect "$page" "gh issue create" "how to report bugs from a pull-only machine"
refute "$page" "$peer_email" "the coworker's email stays off the agent summary"
mine="$(data_cat work/connectors.yaml; data_cat work/sources.yaml)"
expect "$mine" "$peer_email" "the coworker's own email"
case "$mine" in *"$owner_email"*|*"owner"*) fail "an owner value reached the coworker's settings";; esac
# Error case: no plugin installed.
export CAREERBREW_HOME="$SCRATCH/nobody"
expect "$(cb machine new-user --email x@example.com 2>&1 || true)" "install the company plugin first" "error case: no plugin"
echo "ok US-55 second user"
