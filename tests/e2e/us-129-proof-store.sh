#!/usr/bin/env bash
# US-129: one durable, encrypted store of judged proofs of work that every career output reads (issue #647).
# Synthetic data only; the claim, snapshot and reason are canaries that must never reach an agent's output or the event log.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-10T10:00+00:00"
cb init >/dev/null
CLAIM="CANARY-PROOF-CLAIM-647"
SNAP="CANARY-PROOF-SNAPSHOT-647"
REASON="CANARY-PROOF-REASON-647"
PR="https://github.com/example/shop/pull/12"

# 1. Nothing stored: the list is empty and a read creates no file.
expect "$(cb work proofs list)" "proofs: 0" "empty store: the list is empty"
[ ! -e "$CAREERBREW_HOME/work/proofs" ] || fail "a read created the store folder"

# 2. A judge pass saves its proofs: encrypted at rest, with every source's snapshot.
cat >"$SCRATCH/pass.json" <<JSON
{"proofs": [
  {"claim": "$CLAIM led the parser rewrite", "date": "2026-11-03", "project": "parser", "status": "merged", "role": "led",
   "co_owners": ["Sam"], "metric": {"value": "CPU fell 5%", "scope": "the fixture benchmark"},
   "sources": [{"url": "$PR", "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": "$SNAP pull 12 merged"}]},
  {"claim": "$CLAIM explored a cache design", "window": "2026-10", "project": "cache", "status": "research", "role": "executed",
   "sources": [{"url": "https://example.com/doc-a", "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": "$SNAP doc"},
               {"url": "https://example.com/doc-b", "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": "$SNAP doc"}]}
]}
JSON
saved="$(cb work proofs save --file "$SCRATCH/pass.json" --verdict pass --round 2)"
expect "$saved" "proofs saved: 2 added, 0 merged, 0 unchanged, 0 skipped; 2 new snapshot(s)" "a judge pass saves its proofs; the same snapshot is stored once"
expect "$(data_cat work/proofs/records.jsonl)" "$CLAIM" "the claim is saved in the private data"
refute "$(cat "$CAREERBREW_HOME/work/proofs/records.jsonl")" "$CLAIM" "the records are encrypted at rest"
refute "$(cat "$CAREERBREW_HOME"/work/proofs/snapshots/*)" "$SNAP" "the snapshots are encrypted at rest"

# 3. A re-save changes nothing; a newer verdict on the same source merges into the same record.
expect "$(cb work proofs save --file "$SCRATCH/pass.json" --verdict pass --round 2)" "0 added, 0 merged, 2 unchanged" "a re-save of the same proofs changes nothing"
printf '[{"claim": "%s led the parser rewrite", "date": "2026-11-03", "status": "merged", "role": "led", "sources": [{"url": "%s/", "fetched_at": "2026-12-10T09:30:00+00:00", "snapshot": "%s pull 12 merged, released"}]}]' "$CLAIM" "$PR" "$SNAP" |
  cb work proofs save --file - --verdict pass --round 3 >"$SCRATCH/resave.out"
expect "$(cat "$SCRATCH/resave.out")" "0 added, 1 merged, 0 unchanged, 0 skipped; 1 new snapshot(s)" "the same source URL merges: one record, the newest verdict"
expect "$(cb work proofs list --json)" '"count": 2' "still two records"
expect "$(cb work proofs list --role led --json)" '"round": 3' "the newest judge round is kept"

# 4. Query by month, project, role and status.
expect "$(cb work proofs list --month 2026-10)" "proofs: 1" "query by month"
expect "$(cb work proofs list --project parser --status merged --role led --verdict pass)" "proofs: 1" "query by project, status, role and verdict"
expect "$(cb work proofs list --status shipped)" "proofs: 0" "a status with no proof"
ID="$(cb work proofs list --role led --json | "$ROOT/.venv/bin/python" -c 'import json, sys; print(json.load(sys.stdin)["proofs"][0]["id"])')"

# 5. An unjudged source row is stored, and the use views leave it out.
printf '[{"claim": "%s a raw pull request row", "status": "open", "sources": [{"url": "https://github.com/example/shop/pull/31", "fetched_at": "2026-12-10T09:00:00+00:00"}]}]' "$CLAIM" >"$SCRATCH/raw.json"
expect "$(cb work proofs save --file "$SCRATCH/raw.json")" "1 added" "an unjudged row is stored"
expect "$(cb work proofs list --verdict unjudged)" "proofs: 1" "it is listed as unjudged"
promo="$(cb work proofs view promo)"
expect "$promo" "promo view: 2 judged proof(s)" "the promotion view shows judged proofs only"
expect "$(head -n1 <<<"$promo")" "led: 1" "the promotion view puts led first"
monthly="$(cb work proofs view monthly --month 2026-11)"
expect "$monthly" "monthly view: 1 judged proof(s) in 2026-11" "the monthly view filters by month"
linkedin="$(cb work proofs view linkedin)"
expect "$linkedin" "linkedin view: 1 judged proof(s)" "the LinkedIn view shows shipped or merged only"
expect "$linkedin" "privacy scan: required" "each LinkedIn row is flagged for the privacy scan"

# 6. A correction keeps the old value, the reason and the time; a re-save does not undo it.
expect "$(cb work proofs correct "$ID" --field role --value co-led --reason "$REASON")" "role corrected; the old value, the reason and the time are kept (1 correction(s))" "a correction is recorded"
cb work proofs save --file "$SCRATCH/pass.json" --verdict pass --round 3 >/dev/null
history="$(data_cat work/proofs/records.jsonl)"
expect "$history" '"old": "led"' "the old value is kept"
expect "$history" "$REASON" "the reason is kept"
expect "$history" '"at": "2026-12-10T10:00:00+00:00", "field": "role"' "the time is kept"
expect "$(cb work proofs list --role co-led)" "proofs: 1" "a later judge save does not undo the owner's correction"

# 7. Retire marks a stale proof: it stays in the file and readers skip it.
expect "$(cb work proofs retire "$ID" --reason "$REASON")" "retired; it stays in the store and readers skip it" "a proof is retired"
expect "$(cb work proofs list)" "proofs: 2" "readers skip a retired proof"
expect "$(cb work proofs list --retired)" "proofs: 3" "--retired still shows it"
expect "$(cb work proofs view promo)" "promo view: 1 judged proof(s)" "the views skip a retired proof"
expect "$(data_cat work/proofs/records.jsonl)" "$CLAIM led the parser rewrite" "a retired proof is never deleted"

# 8. Import an evidence cache folder: an index that maps each claim to its files, plus JSON lines.
CACHE="$SCRATCH/cache"
mkdir -p "$CACHE"
printf '{"url": "https://github.com/example/shop/pull/40", "fetched_at": "2026-12-09T08:00:00Z", "content": "%s pull 40"}' "$SNAP" >"$CACHE/pr-40.json"
printf '{"claims": {"%s fixed the flaky test": {"status": "shipped", "role": "led", "date": "2026-11-20", "verdict": "pass", "round": 1, "files": ["pr-40.json", "../pass.json", "gone.txt"]}}}' "$CLAIM" >"$CACHE/index.json"
printf '{"claim": "%s a raw row from the cache", "url": "https://github.com/example/shop/pull/41", "status": "open"}\nnot json\n' "$CLAIM" >"$CACHE/rows.jsonl"
imported="$(cb work proofs import "$CACHE")"
expect "$imported" "proofs imported: 2 added, 0 merged, 0 unchanged, 3 skipped; 1 new snapshot(s)" "the cache is imported; a file outside the folder, a missing file and a bad line are skipped and counted"
expect "$(cb work proofs import "$CACHE" --json)" '"unchanged": 2' "a second import changes nothing"
expect "$(cb work proofs view linkedin)" "linkedin view: 1 judged proof(s)" "an imported judged proof is in the views"
expect "$(ls "$CACHE" | tr '\n' ' ')" "index.json pr-40.json rows.jsonl" "the cache folder is unchanged"

# 9. Refusals name the field, never the text, and store nothing.
printf '[{"claim": "%s no scope", "date": "2026-11-03", "status": "merged", "role": "led", "metric": "3x faster"}]' "$CLAIM" >"$SCRATCH/bad.json"
bad="$(cb work proofs save --file "$SCRATCH/bad.json" --verdict pass 2>&1 || true)"
expect "$bad" "proof 1: a metric needs its scope" "error case: a metric with no scope"
expect "$bad" "(breaks US-129)" "the error names the story"
expect "$(cb work proofs correct p0000000000 --field role --value led --reason x 2>&1 || true)" "no proof has this id" "error case: an unknown id"
expect "$(cb work proofs list --month 2026-13 2>&1 || true)" "a month is written YYYY-MM" "error case: a bad month"
expect "$(cb work proofs import "$SCRATCH/nope" 2>&1 || true)" "does not exist" "error case: a missing cache folder"
expect "$(cb work proofs list --status done 2>&1 || true)" "invalid choice" "error case: an unknown status"
expect "$(cb work proofs list --retired)" "proofs: 5" "a refused save stores nothing"

# 10. Privacy: an agent's output and the event log hold ids, enums and counts only.
all="$saved$(cat "$SCRATCH/resave.out")$promo$monthly$linkedin$imported$bad$(cb work proofs list --retired)$(cb work proofs list --retired --json)$(cb work proofs view monthly --json)"
for secret in "$CLAIM" "$SNAP" "$REASON" "parser" "Sam" "example.com" "CPU fell"; do
  refute "$all" "$secret" "privacy: business text never prints to an agent"
  refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "$secret" "privacy: business text never reaches the event log"
done

# 11. Where business text may show (a plugin policy here), the list carries the claim, the metric with its scope and the links.
mkdir -p "$SCRATCH/p" && printf 'name: allow\nversion: 0.1.0\npolicy: {agent_may_read_business: true}\n' >"$SCRATCH/p/careerbrew-plugin.yaml"
cb plugin add "$SCRATCH/p" >/dev/null
shown="$(cb work proofs list --retired)"
expect "$shown" "$CLAIM led the parser rewrite" "the owner sees the claim"
expect "$shown" "metric: CPU fell 5% (the fixture benchmark)" "the owner sees the metric with its scope"
expect "$shown" "$PR (fetched 2026-12-10T09:30:00+00:00)" "the owner sees each source and its fetch time"
expect "$(cb work proofs view monthly)" "cache: 1" "the monthly view groups by project"

event_seen work.proofs
echo "ok US-129"
