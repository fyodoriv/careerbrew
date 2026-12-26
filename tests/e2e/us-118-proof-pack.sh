#!/usr/bin/env bash
# US-118: a private proof pack of work accomplishments with a LinkedIn draft; public facts only.
# Synthetic data and a synthetic plugin only. CANARYZEBRA9 is a planted internal project name
# that only the plugin's own terms file lists: it must never print or reach the page.
source "$(dirname "$0")/lib.sh"
seed_jobs
printf 'public_repos: [example/open-tool]\n' >> "$CAREERBREW_HOME/profile.yaml"
INTERNAL="CANARYZEBRA9"
INTERNAL_DAY="CANARY-DAY"

# 1. Empty: the pack still ends with a run page.
out="$(cb work linkedin --pack)"
expect "$out" "proof-pack: ok: proof pack: 0 accomplishment(s)" "an empty pack is a run page"
reports="$CAREERBREW_HOME/out/reports"
set -- "$reports"/proof-pack-*.html
[ "$#" -eq 1 ] && [ -f "$1" ] || fail "the empty run writes one named report"
empty_page="$1"
printed_path="$(sed -n 's/^page: //p' <<<"$out")"
[ "$printed_path" -ef "$empty_page" ] || fail "stdout names the empty pack's report"

# 2. Evidence: a public PR, a private PR with a ticket key, and a note naming the internal project.
printf '%s\n' \
  '{"id": "pr:1", "kind": "pr", "repo": "example/open-tool", "title": "perf: cut p99 latency 40% in the parser", "url": "https://github.com/example/open-tool/pull/12", "at": "2026-09-01T10:30:00Z", "tags": ["impact"], "origin": "user"}' \
  '{"id": "pr:2", "kind": "pr", "repo": "corp/billing-core", "title": "PROJ-77: migrate billing to the new queue", "url": "https://github.com/corp/billing-core/pull/9", "at": "2026-09-02", "tags": ["impact"], "origin": "user"}' \
  | data_write work/evidence.jsonl
cb work note "Led the $INTERNAL incident review" --tags ownership --impact "MTTR down from 3 hours to 40 minutes" >/dev/null

# 3. A plugin adds proof rows (one malformed) and lists the internal name in its own terms.
p="$SCRATCH/plugin-proofs"
mkdir -p "$p"
printf 'name: proofs-demo\nversion: 1.0.0\nprovides:\n  proofs: proofs.yaml\nsensitive_terms: terms.txt\n' > "$p/careerbrew-plugin.yaml"
printf '%s\n' "$INTERNAL" "$INTERNAL_DAY" > "$p/terms.txt"
cat > "$p/proofs.yaml" <<YAML
proofs:
  - title: Shipped the $INTERNAL rollout to 3 regions
    at: 2026-08-28
    metric: error rate -25%
    ticket: PROJ-5
    links: [https://wiki.canary-internal.example/rollout]
  - title: Mentored four engineers to promotion
    at: $INTERNAL_DAY
    tags: [leadership, $INTERNAL]
    links: [{url: 'https://github.com/example/open-tool/pull/30', public: true}]
  - just text
YAML
cb plugin add "$p" >/dev/null

out="$(cb work linkedin --pack --role "Staff Software Engineer")"
expect "$out" "proof-pack: blocked: proof pack: 5 accomplishment(s), 5 kept, 4 item(s) held back as internal" "counts in the summary line"
set -- "$reports"/proof-pack-*.html
[ "$#" -eq 2 ] || fail "the populated run writes one additional named report"
page_path="$1"
if [ "$page_path" = "$empty_page" ]; then page_path="$2"; fi
printed_path="$(sed -n 's/^page: //p' <<<"$out")"
[ "$printed_path" -ef "$page_path" ] || fail "stdout names the populated pack's report"
cmp -s "$page_path" "$reports/latest.html" || fail "latest.html is the populated proof pack"
page="$(cat "$page_path")"
summary="$(cb report latest --json)"
expect "$page" "held back: internal" "dropped items are marked"
expect "$page" "Mentored four engineers to promotion." "a plugin row is on the page"
expect "$page" "https://github.com/example/open-tool/pull/12" "a public repo PR link is kept"
expect "$page" "40%" "numbers are kept"
expect "$page" "2026-09-01" "an evidence timestamp keeps its calendar day"
expect "$page" "2026-08-28" "a YAML date keeps its calendar day"
expect "$page" "Staff Software Engineer | " "a suggested headline with the role title"
expect "$page" "Recent results" "suggested About text includes results"
expect "$page" "Role bullet 1" "suggested role bullets"
expect "$summary" '"held_tickets": 2' "the summary counts held-back ticket keys"
expect "$summary" "1 plugin proof row(s) skipped" "a malformed plugin row is a blocker"
for bad in "$INTERNAL" "$INTERNAL_DAY" "T10:30:00" "PROJ-77" "PROJ-5" "billing-core" "canary-internal" "$CANARY_EMPLOYER" "$CANARY_PERSON"; do
  refute "$out$page$summary" "$bad" "privacy: $bad never reaches stdout, the page, or the summary"
done
refute "$out$summary" "Mentored" "stdout and the summary hold counts only"
event_seen report.write
echo "ok US-118"
