#!/usr/bin/env bash
# US-17: know every step of a company's interview loop, with what is evaluated, tips, traps, and sources.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
for c in Google Amazon Stripe GitLab Datadog; do
  expect "$(cb interview "$c")" "sourced company loop" "$c has a sourced loop"
done
out="$(cb interview Stripe --show)"
expect "$out" "## 1." "steps listed"
expect "$out" "- Tip:" "tips listed"
expect "$out" "- Avoid:" "traps listed"
expect "$out" "They evaluate:" "evaluation criteria listed"
expect "$out" "## Sources" "sources listed"
expect "$out" "https://" "source URLs"
expect "$out" "Loop checked: 2026-10-18" "the guide shows when the loop's sources were read (#782)"
refute "$(cb interview "Tiny Unknown Startup" --show)" "Loop checked:" "a default loop has no company checked date"
refute "$(cb interview Stripe)" "partial" "a loop with every kind of round is not partial"
expect "$(cb interview GitLab)" "partial sourced company loop" "a loop with no sourced system design round is partial"
expect "$(cb interview GitLab --show)" "Partial loop: the sources name no system design round." "the guide labels the partial loop"
out="$(cb interview "Tiny Unknown Startup")"
expect "$out" "shared default loop" "error case: unknown company falls back to the default loop, marked as such"
expect "$(cb interview "Tiny Unknown Startup" --show)" "careerbrew-company-research skill" "the loop builder can fill the missing steps"
expect "$(cb interview "Tiny Unknown Startup" --level 1 --show)" "Recruiter screen" "default loop has the shared steps"
seed_jobs
expect "$(cb jobs interview-gaps)" "research next:" "pipeline companies without a loop are listed"
echo "ok US-17 interview"
