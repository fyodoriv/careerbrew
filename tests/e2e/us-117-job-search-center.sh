#!/usr/bin/env bash
# e2e: weight: 120  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# US-117: the job-search command center. One read-only page from the data careerbrew already keeps: the target and
# its timeline, the openings by source, the job news page, the pipeline, hours, and the next 3 actions.
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
cb init >/dev/null
# 1. The builder and the endpoint on synthetic data: the timeline, openings, news, follow-ups, the empty folder,
#    a read that writes nothing, and the corporate refusal.
out="$(cd "$ROOT" && cargo test --locked -p careerbrew-cli --test port_jobs_center --test step_map_d_more 2>&1)" || { echo "$out"; fail "command center tests"; }
# Timeline, openings by source, news, follow-ups, next 3 actions, read-only, corporate refusal.
expect_tests "$out" the_command_center_cases the_command_center_reads_the_latest_news_as_text_without_writing
# Issue #2552: the native program names its own limit for a deeply nested file, so Python's test stays.
out="$(cd "$ROOT" && .venv/bin/python -m pytest -q -p no:cacheprovider tests/unit/test_job_search_center.py -k deeply_nested 2>&1)" || { echo "$out"; fail "a deeply nested job-switch file"; }
expect "$out" " passed" "a deeply nested job-switch file is a broken file, not a server error"
# 1b. Issue #721: the ranking follows reports scored after the saved strategy, and closed postings are marked.
out="$(cd "$ROOT" && cargo test --locked -p careerbrew-cli --test port_jobs_center --test step_map_d_jobs 2>&1)" || { echo "$out"; fail "fresh strategy and closed postings"; }
# A new report is suggested with no CLI call; a closed posting is marked, goes last and is never suggested.
expect_tests "$out" the_command_center_cases closed_postings_and_link_keys
# 1c. Issue #1331: the skill's three filters name plan gaps, employer asks and job-search words in work text.
switch_report() { (cd "$ROOT" && cargo run --locked --quiet -p careerbrew-reports --bin switch-report -- "$@"); }
out="$(cd "$ROOT" && cargo test --locked -p careerbrew-reports --lib plan_checks 2>&1)" || { echo "$out"; fail "job-switch plan gaps"; }
# Six gaps are each caught, employer asks and job-search words are named, and good plans print no problem.
expect_tests "$out" a_good_plan_has_no_problem each_gap_is_flagged_by_its_own_check_alone \
  each_clear_employer_pair_is_refused work_text_with_job_search_words_is_named
sample="$ROOT/tests/fixtures/job-switch/sample-plan.json"
out="$(switch_report gaps <"$sample" 2>&1)" || fail "the sample plan has a gap: $out"
[ -z "$out" ] || fail "a good plan printed: $out"
switch_report employer <"$sample" || fail "the sample plan was refused"
if out="$(echo "Book the interview" | switch_report work-words)"; then fail "a job-search word passed as work text"; fi
expect "$out" "interview" "the blocked word is named"
# 1d. Every filter command the skill prints parses in bash.
commands="$(grep -o '`cargo run [^`]*switch-report[^`]*`' "$ROOT/skills/careerbrew-switch-strategy/SKILL.md" | tr -d '`')"
[ -n "$commands" ] || fail "the skill prints no switch-report command"
while IFS= read -r command; do
  printf '%s\n' "$command" >"$SCRATCH/skill-command.sh"
  bash -n "$SCRATCH/skill-command.sh" || fail "the skill's command does not parse: $command"
done <<<"$commands"
# 2. The CLI feeds the page: a job-search goal is the target the timeline plans back from.
expect "$(cb goals set "Staff engineer, remote" --kind job-search --date 2027-04-05)" "Staff engineer, remote" "a job-search goal sets the target"
# 3. The web app on the shared seed: every block shows, the openings name their source, nothing is written.
cd "$ROOT/web"
out="$(env -u CAREERBREW_HOME -u CAREERBREW_NOW npx playwright test --reporter=line e2e/job-search.spec.ts 2>&1)" || { echo "$out"; fail "command center e2e"; }
expect "$out" "11 passed" "Command center shows every block from the seed, a target with its milestones and a follow-up, and the daily scan line"
[ -s "$CAREERBREW_E2E_OUT/job-search-center.png" ] || fail "screenshot of the Command center"
echo "ok US-117 job search command center"
