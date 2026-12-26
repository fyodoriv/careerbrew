#!/usr/bin/env bash
# US-26: every strategy rule, metric, interview tip, and company fact cites a public source.
source "$(dirname "$0")/lib.sh"
check_sources="$(xtask_tool check-sources)"
out="$(cd "$ROOT" && "$check_sources" 2>&1)" || { printf '%s\n' "$out" >&2; fail "the gate's sources check passes on the repo"; }
expect "$out" "0 problem(s)" "the knowledge base is fully sourced"
expect "$out" "5 companies" "the base set: five sample companies"
# error case: an unsourced company fact fails the gate (run on a scratch copy)
cp -R "$ROOT/knowledge" "$ROOT/config" "$SCRATCH/"
printf 'id: bad\nname: Bad Co\nloop:\n  - {step: behavioral, notes: unsourced claim}\nsources: []\n' > "$SCRATCH/knowledge/companies/bad.yaml"
out="$(cd "$SCRATCH" && "$check_sources" 2>&1)" && fail "an unsourced company fact fails the sources check"
expect "$out" "company bad loop 1: no sources" "unsourced loop step fails"
cb init >/dev/null
expect "$(cb interview Google --show)" "Sources" "guides print their sources"
echo "ok US-26 sources"
