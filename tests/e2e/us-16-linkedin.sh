#!/usr/bin/env bash
# US-16: a public-safe LinkedIn Experience block from my work results, ready to paste.
source "$(dirname "$0")/lib.sh"
# Keep the reported file path in the regression case from #422.
export CAREERBREW_HOME="$SCRATCH/svc-data"
seed_jobs
seed_repo "$SCRATCH/svc"
echo "sources: [{kind: git, path: '$SCRATCH/svc', authors: [me@example.com]}]" > "$CAREERBREW_HOME/work/sources.yaml"
cb work collect >/dev/null
cb work note "Led the $CANARY_EMPLOYER svc on-call rotation redesign" --tags leadership --impact "pages per week down 60%" >/dev/null
out="$(cb work linkedin --role "Senior Software Engineer" --show)"
expect "$out" "chars" "reports size against the limit"
expect "$out" "never posts" "says careerbrew does not post"
# --show separates the status lines from the paste-ready text with a blank line.
block="${out#*$'\n\n'}"
expect "$block" "• " "has bullets"
expect "$block" "60%" "keeps numbers by default"
refute "$block" "$CANARY_EMPLOYER" "no sensitive term in public text"
refute "$block" "svc" "no repo name in public text"
refute "$block" "feat:" "no commit prefixes"
cb work note "Ran the zebra-oncall rotation and rotated bot token test-token-0-not-real on k8s-prod-useast1" --tags ownership --impact "pages down 30%" >/dev/null
out="$(cb work linkedin --show)"
refute "$out" "test-token" "token-shaped words never published"
refute "$out" "useast1" "resource names never published"
expect "$out" "may be internal names: zebra-oncall" "suspect words listed for review"
block="$(cat "$CAREERBREW_HOME/out/linkedin.md")"
[ "${#block}" -le 2001 ] || fail "block exceeds LinkedIn's 2000-char limit"
# error case: policy forbids public metrics
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-acme"
printf '  public_metrics: false\n' >> "$SCRATCH/plugin-acme/careerbrew-plugin.yaml"
cb plugin add "$SCRATCH/plugin-acme" >/dev/null
out="$(cb work linkedin --show)"
expect "$out" "public metrics removed by policy" "policy removes numbers"
refute "$out" "60%" "number removed"
! grep -q '[0-9]' "$CAREERBREW_HOME/out/linkedin.md" || fail "no digit stays in the block when the policy forbids public numbers (#787)"
echo "ok US-16 linkedin"
