#!/usr/bin/env bash
# e2e: weight: 120  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# e2e: serial: its step_rust28a cases start target/debug/careerbrew-native, which another story's cargo build replaces (#2767).
# US-37: the web app's API is local-only: token required, foreign Host refused, job views blocked on corporate machines (and their sidebar group hidden), responses never cached or framed;
# `careerbrew open` stops a careerbrew server on its port that nothing tracks and opens a working link (issue #118).
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
# Only the step_rust28a and step_week_view cases asserted here: the gate's replay job runs both suites (#3056).
out="$(cd "$ROOT" && scripts/native-suites.sh run \
  step_rust28a::native_session_cookies_do_not_authorize_other_api_routes \
  step_rust28a::the_rust_server_runs_with_no_python \
  step_week_view::the_planner_views_answer_as_python_or_hand_over \
  web_rows_server web_sign_in 2>&1)" || { echo "$out"; fail "API tests"; }
# API guard tests: the exit code above fails on a failure, this fails on a proof that did not run.
expect_tests "$out" native_session_cookies_do_not_authorize_other_api_routes the_rust_server_runs_with_no_python \
  the_planner_views_answer_as_python_or_hand_over a_company_page_lists_its_sources_by_title_in_every_server \
  a_corporate_machine_blocks_the_job_cards_and_library_views a_task_is_added_and_finished_and_bad_requests_say_so \
  a_view_needs_the_token_and_this_machines_host an_api_answer_and_a_page_are_never_cached_or_framed the_week_view_plans_ahead_without_writing_a_plan \
  serve_prints_no_token_into_a_pipe
# No change on a repeat read, a new version after each evidence, inbox and log
# write, and a 401 with a wrong token.
change_case=the_change_version_moves_with_each_kind_of_data_write
out="$(cd "$ROOT" && scripts/native-suites.sh run "web_rows_views::$change_case" 2>&1)" || { echo "$out"; fail "the change version"; }
expect_tests "$out" "$change_case"
# The native card fixture covers both reporting an explanation and a missing card.
card_case=the_web_app_shows_no_failed_rows_and_saves_rules_only_when_confirmed
out="$(cd "$ROOT" && scripts/native-suites.sh run "step_map_b::$card_case" 2>&1)" || { echo "$out"; fail "report a card explanation"; }
expect_tests "$out" "$card_case"
# Real servers on a free port from the OS (never 8765), each stopped in teardown.
if command -v lsof >/dev/null 2>&1 && command -v ps >/dev/null 2>&1; then
  # The hung lookups put a stand-in lsof on PATH. A Mac asks only the system one.
  hung_suite="" hung_cases=()
  if [ "$(uname -s)" = Linux ]; then
    hung_suite=step_hangs::open_outlasts_a_
    hung_cases=(open_outlasts_a_listener_lookup_that_hangs open_outlasts_a_lookup_whose_child_keeps_the_pipe)
  fi
  out="$(cd "$ROOT" && scripts/native-suites.sh run step_map_c6_serve $hung_suite 2>&1)" || { echo "$out"; fail "untracked server on the port"; }
  # open stops and replaces an untracked web app server, never another program, and two starts share one server.
  expect_tests "$out" open_replaces_an_untracked_server_with_a_link_that_works open_replaces_a_server_with_another_token \
    two_opens_at_once_leave_one_tracked_server \
    ${hung_cases[@]+"${hung_cases[@]}"} open_never_stops_a_program_that_is_not_careerbrew
else
  echo "skip: lsof or ps missing, so open cannot find the server on its port (scripts/doctor.sh says so)"
fi
cd "$ROOT/web"
# The seed saves its backend in settings. The later CLI check owns a separate home.
mkdir -p "$SCRATCH/browser"
: > "$SCRATCH/browser/.data.careerbrew-test-owner"
out="$(CAREERBREW_HOME="$SCRATCH/browser/data" npx playwright test --reporter=line -g "refuses requests without the token|corporate machine: the Job search group|Slack setup blocks sending without a connector" 2>&1)" || { echo "$out"; fail "browser-side token, corporate sidebar and disconnected Slack checks"; }
expect "$out" "3 passed" "no token, no data; no blocked group on a corporate machine; no send without a connector"
[ -s "$CAREERBREW_E2E_OUT/corporate-sidebar.png" ] || fail "screenshot of the corporate sidebar"
# careerbrew open: starts the app on its port and hands the signed-in link to the browser, never to stdout
cd "$ROOT"
cb init >/dev/null
trap 'web_stop; rm -rf "$SCRATCH"' EXIT
fake_browser
out="$(cb open --view week)"
expect "$out" "opened the web app in your browser" "open hands the link to the browser"
refute "$out" "token" "the token never prints"
expect "$(cat "$FAKE_BROWSER_LOG")" "#/week&token=" "the browser gets the view and the token"
port="$(data_cat day/web.json | story_data field port)"
status=0
out="$(cb serve --port "$port")" || status=$?
[ "$status" = 1 ] || fail "serve must refuse the running web app's port"
expect "$out" "port $port is taken" "serve names the busy port"
refute "$out" "token" "serve keeps the running app's token private"
web_stop
echo "ok US-37 web API"
