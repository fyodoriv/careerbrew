#!/usr/bin/env bash
# e2e: weight: 120  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# US-64: a view opened again answers from the server's memory, a read never looks like new data,
# and a write by any process still shows within one poll of /api/changes. The server warms the work
# views at start and after new data, so their first open answers from memory too (issue #142).
source "$(dirname "$0")/lib.sh"
# 1. The rules, against the native web server: hit on repeat, miss after a write, a setting, the clock, or a POST;
#    the cached-repeat time limit for /api/daylog; the content-free web.api event; an idle watcher cycle
#    moves no version, and a cycle that adds a result or a notification still does.
out="$(cd "$ROOT" && { cargo test --locked -p careerbrew-web --test response_cache &&
  cargo test --locked -p careerbrew-web --lib -- response_cache route_names_never_hold &&
  cargo test --locked -p careerbrew-cli --test port_api_cache &&
  cargo test --locked -p careerbrew-cli --test day_log a_repeated_api_daylog_read; } 2>&1)" || { echo "$out"; fail "native response cache tests"; }
expect_tests "$out" a_view_is_reused_until_one_of_its_inputs_changes a_write_during_a_build_keeps_that_body_out_of_the_cache \
  a_build_older_than_a_write_is_dropped_and_the_entries_stay_bounded route_names_never_hold_a_path_parameter \
  the_day_log_and_the_views_that_plan_from_now_answer_from_memory a_repeated_api_daylog_read_rewrites_no_file
out="$(cd "$ROOT" && cargo test --locked -p careerbrew-cli --test step_rust29f_changes --test rows_map_2088_view_versions --test rows_watch_idle --test port_map_2088_web --test step_map_d_more 2>&1 && cargo test --locked -p careerbrew-web --lib version 2>&1)" || { echo "$out"; fail "response cache tests"; }
# Idle watcher cycles, block endpoints, the warmer and the tab key.
expect_tests "$out" a_work_turn_keeps_new_evidence_like_python new_day_results_move_both_versions the_work_views_subscribe_to_live_changes \
  cached_and_live_views_ignore_skipped_files the_live_view_list_is_read_from_the_web_app an_idle_turn_moves_no_version_and_a_new_result_moves_both \
  the_tab_key_belongs_to_one_authenticated_server_and_can_be_disabled dashboard_blocks_match_the_whole_dashboard_and_keep_their_own_cache_entry \
  the_warmer_skips_builds_when_the_cache_is_off the_listener_serves_a_burst_larger_than_the_old_backlog \
  the_warmer_builds_the_initial_views_and_refreshes_after_a_new_result a_standalone_inbox_agrees_with_the_day_log \
  an_unknown_focus_block_answers_with_a_dashboard_404 ladder_blocks_of_one_build_share_one_promotion_assessment
# Idle with notifications on and every source due, a change by a notification only, and a kept old
# notification have no native case yet, so Python's stay.
out="$(cd "$ROOT" && .venv/bin/python -m pytest -q -p no:cacheprovider tests/unit/test_watch_idle.py 2>&1)" || { echo "$out"; fail "idle watcher cycles"; }
expect "$out" " passed" "an idle watcher cycle moves no version, and a new notification does"
# 2. The seeded web app: two requests per view. Every cached view answers the second from memory,
#    and no read moved the change version. Then an idle `day watch once` moves nothing, and every
#    cached view still answers from memory. Times are printed for the record, not asserted (machine load).
native_build || fail "careerbrew-native did not build"  # api-timing serves the release program
timing="$(xtask_tool api-timing)"
CAREERBREW_WEB_SEED_BIN="$(xtask_tool web-seed)"  # api-timing serves under a made-up HOME, where cargo must not run
export CAREERBREW_WEB_SEED_BIN
out="$(cd "$ROOT" && "$timing" --check 2>&1)" || { echo "$out"; fail "cached views on the e2e seed"; }
echo "$out"
expect "$out" "/api/daylog" "the day log was timed"
expect "$out" "/api/changes version moved during the reads: no" "a read does not look like new data"
expect "$out" "/api/changes version moved by an idle watcher cycle: no" "an idle watcher cycle does not look like new data"
re='cached views answered from memory after the idle cycle: ([0-9]+)/([0-9]+)'
[[ "$out" =~ $re ]] && [ "${BASH_REMATCH[1]}" = "${BASH_REMATCH[2]}" ] && [ "${BASH_REMATCH[1]}" -gt 0 ] || fail "cached views stay hits across an idle cycle"
for when in "their first open" "the first open after new data"; do
  re="warm views answered $when from memory: ([0-9]+)/([0-9]+)"
  [[ "$out" =~ $re ]] && [ "${BASH_REMATCH[1]}" = "${BASH_REMATCH[2]}" ] && [ "${BASH_REMATCH[1]}" -ge 14 ] || fail "every warm view answers $when from memory"
done
# 3. Error case: the setting names its range.
expect "$(cb config set web_cache_seconds 99999 2>&1 || true)" "from 0 to 3600" "a bad web_cache_seconds names the range"
cb config set web_cache_seconds 0 >/dev/null
expect "$(cb config)" "web_cache_seconds" "the setting is listed with its source"
expect "$(cb config set web_tab_cache maybe 2>&1 || true)" "use true or false" "a bad web_tab_cache names the values"
cb config set web_tab_cache false >/dev/null
expect "$(cb config)" "web_tab_cache" "the page cache setting is listed with its source"
echo "ok US-64 fast views"
