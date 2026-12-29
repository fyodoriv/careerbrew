#!/usr/bin/env bash
# e2e: weight: 100  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# e2e: exclusive: step_rust28a restarts servers from target/debug/careerbrew-native, and another story's cargo build replaces that file (#2767).
# US-71: the web app stays signed in across restarts (issue #141): one token, encrypted at rest, reused until
# `careerbrew web rotate-token` or web_token_max_days; a cookie plus origin proof signs in a
# reload, a new tab, or a bookmark; a cross-site page gets nothing; the token never reaches a log or an agent's stdout.
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
cd "$ROOT/web"
# Its own synthetic home and web app, started by `careerbrew open`: restart and reload, a bookmark, a cross-site page, rotate-token.
out="$(env -u CAREERBREW_HOME npx playwright test --reporter=line e2e/signin.spec.ts 2>&1)" || { echo "$out"; fail "browser sign-in across a restart"; }
expect "$out" "5 passed" "a signed-in tab works without localStorage, exercise errors keep their reasons, an old tab and a bookmark work after a restart; a cross-site page is refused; rotate-token signs tabs out and the sign-in page signs them in"
for shot in signin-page signin-bookmark; do [ -s "$CAREERBREW_E2E_OUT/$shot.png" ] || fail "screenshot $shot"; done
# Only the step_rust28a cases asserted here: the gate's replay job runs the whole suite (#3056).
out="$(cd "$ROOT" && scripts/native-suites.sh run web_sign_in \
  step_rust28a::open_adopts_or_writes_the_token_it_needs \
  step_rust28a::open_and_notify_open_write_the_first_token_as_python_does \
  step_rust28a::open_renews_an_expired_token 2>&1)" || { echo "$out"; fail "web token tests"; }
# Stable token, cookie attributes, cross-site refusal, rotate, max age, and no token in logs.
expect_tests "$out" a_started_server_keeps_the_stored_token_across_a_restart open_and_notify_open_write_the_first_token_as_python_does \
  a_tab_with_the_token_gets_an_httponly_strict_cookie_for_127_0_0_1 the_cookie_restores_the_token_for_this_apps_own_pages_only \
  every_other_api_route_still_needs_the_token_header rotate_token_signs_out_the_old_token_at_once \
  rotate_token_runs_from_the_web_app_only_when_confirmed the_token_expires_after_web_token_max_days open_renews_an_expired_token \
  the_max_age_setting_is_validated the_sign_in_page_button_opens_a_signed_in_tab_without_returning_the_token \
  a_sign_in_button_that_opens_no_browser_answers_409_and_logs_a_refusal the_sign_in_page_button_makes_a_new_token_when_the_old_one_expired \
  open_adopts_or_writes_the_token_it_needs serve_prints_no_token_into_a_pipe web_token_events_are_content_free \
  a_token_that_cannot_be_saved_answers_500_and_logs_an_error_event a_folder_at_the_token_path_answers_500_and_logs_its_class

# The real CLI on the story's synthetic home: the confirm, the setting, encryption at rest, and content-free events.
cb init >/dev/null
out="$(cb web rotate-token 2>&1)" && fail "rotate-token without --yes must refuse"
expect "$out" "rerun with --yes" "rotate-token asks for --yes: it signs out every open tab"
out="$(cb web rotate-token --yes)"
expect "$out" "careerbrew open" "rotate-token names the command that signs you in again"
tok="$(data_cat day/web-token.json | story_data field token)"
[ -n "$tok" ] || fail "a token was made"
refute "$out" "$tok" "rotate-token never prints the token"
head -c 5 "$CAREERBREW_HOME/day/web-token.json" | grep -q "CBV1" || fail "the token file is encrypted at rest"
refute "$(cat "$CAREERBREW_HOME/day/web-token.json")" "$tok" "no plaintext token on disk"
out="$(cb config set web_token_max_days 0 2>&1)" && fail "web_token_max_days 0 must be refused"
expect "$out" "1 to 365" "the max age is validated"
cb config set web_token_max_days 14 >/dev/null
expect "$(cb config)" "web_token_max_days" "the max age is in the settings table"
event_seen web.token
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "$tok" "the event log holds no token"
echo "ok US-71 web sign-in"
