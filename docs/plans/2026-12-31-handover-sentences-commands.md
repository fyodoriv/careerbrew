# Command handovers (#3490)

- **Hypothesis**: comparing each documented sentence with the ledger and the program finds the valid inputs that nobody planned for, before the removal does.
- **Measurement**: the table in the pull request (native / decided / missing / old text) and the new test on hosted CI.
- **Success**: every sentence has a result, 0 "missing" inputs are left without a repair or an issue, and 0 sentences say that Python serves an input that the native program serves.
- **Pivot**: if more than 10 inputs are missing, stop repairing, file the issues in groups by command, and the removal waits for them.
- **Anchor**: #3488; `docs/rust-migration.md`, "Input handover ledger (#1828)"; #2767.

## Results

The search at `8bc11a3f2` returned 358 lines. Line numbers below use that snapshot of `docs/rust-migration.md` unless the row names a migration note.
Ledger numbers refer to `config/handover-ledger.csv` at `bdc77a5f35ad`, before #3486 added 14 rows, except for line 1195 added in #3490.
Look up each test by function name in `crates/cbcli/tests`.
The tests run the native side directly. A refusal with its own normal error code counts as native.

| Result | Count | Unit |
|---|---:|---|
| native | 71 | input groups already handled |
| decided | 45 | groups covered by a refusal, including five environment decisions, one saved row and one missing plugin digest decided here |
| missing | 7 | six groups repaired here and one tracked in #3494 |
| old text | 27 | historical lines dropped before grouping |

Each input group represents one cause. The same cause can affect several commands, and one line can mention several causes.
The table covers 170 search matches plus the mail note and three additional sentences identified in #3494.
The historical lines are 3682, 3845, 3984, 4098, 4209, 4354, 6718, 8664, 8702, 8737, 8769, 9002, 10041, 10113, 10169, 10177, 10191, 10196, 14257, 15150, 15429, 15493, 15774, 16238, 16432, 17186 and `3232.md:33`.
The remaining lines split as follows.

- Web requests and pages (#3491), 26 lines at 7195, 7359, 7387, 7473, 9457, 9465, 9616, 9620, 9624, 9672, 12977, 13024, 13032, 13068, 13073, 13300, 13383, 13797, 13808, 13823, 15160, 15705, 16060, 17146, 17265, 17467.
- Watcher turn inventory and inbox (#3488), 31 lines at 5132, 5138, 5143, 5167, 5183, 5188, 5198, 5204, 5221, 5222, 5225, 5243, 5277, 5298, 5299, 5308, 5309, 5320, 5323, 9162, 14504, 14609, 14651, 15438, 15439, 15763, 15866, 15893, 16042, 16125, 16127.
- Other matches include the two board references in `docs/agent-commands.md`, 25 migration note comparisons and 76 lines about recorded answers, routing, negative assertions, tests or measurements. These do not claim a command needs Python for an input. The main file lines are 50, 59, 121, 146, 158, 221, 310, 452, 672, 689, 731, 885, 922, 1048, 1102, 1103, 1288, 2009, 2484, 4706, 5082, 5603, 8826, 8851, 9054, 9434, 12166, 12509, 12577, 12810, 12874, 13246, 13346, 13450, 13479, 13486, 13906, 14110, 14335, 14540, 14702, 14724, 14866, 14961, 15017, 15342, 15590, 15692, 15730, 15738, 15809, 15910, 16003, 16009, 16015, 16023, 16029, 16064, 16201, 16461, 16739, 16865, 16957, 16970, 17018, 17068, 17090, 17299, 17442, 17464, 17511, 17574, 17658, 17704, 17768, 17863.

## Direct tries

Each try used the native binary with a temporary home, a synthetic key path and UTC.
The initial checks returned 0 for `day run --json`, `day watch status`, `config set serve_port 8123`, `day check`, `day history`, `day plan`, `day loop status`, `day render` and `work measure`.
`privacy scan --file` on the synthetic settings inside the data root returned 1 for a protected path.

The first five repaired groups returned 64. Compact and week dates made `day log` return 64 and `start` exit 1 after writes.
After the repair, startup with an empty workweek returns 1 and names `work_days` in both refresh modes.
With the knowledge flag set to 1, seven commands (including both startup modes) finish with 0 and unconfirmed send returns 2.
The task ID and saved reason cases return 0 and print `[REDACTED]`.
Startup returns 0 beside each dated PM file.

## Evidence

| Line | Command | Input | Result | Proof |
|---|---|---|---|---|
| 169 | `start` | Empty workweek with either refresh mode | missing | `start_without_a_workday_names_the_setting_before_writing` |
| 465 | `day watch once` | Secret calendar through proxy | decided | ledger 211, `proxied_subscription_hands_over_before_the_keychain_or_request` |
| 929, 12488, 13086 | `day plan` | Outlook connector without a token | native | `day_plan_skips_an_outlook_connector_without_a_token` |
| 932 | `day plan, day next` | Task estimates saved as text | native | `day_plan_reads_a_text_estimate_as_python_does` |
| 937 | `learn list` | Collection as card ID | decided | ledger 822 |
| 937, 939 | `work feed transcript` | Broken roster when storing an event | decided | ledger 819 |
| 942, 14465 | `work feed transcript` | Mapped reply with invalid number, surrogate or block type | decided | ledger 824 |
| 962 | `day check` | Broken job search settings | decided | `the_work_day_refuses_broken_job_search_settings` |
| 13211, 15539, 15541, 15542 | `day next, day plan, day end, day log` | Unreadable saved plan, task, note or goal, including days with meetings or projects | decided | ledger 970, `a_meeting_hands_over_the_files_day_next_does_not_read`, `the_day_commands_refuse_a_file_that_stops_python` |
| 993, 9393, 9412, 14300 | `checkup` | Online refresh of stale source refs | native | `checkup_refreshes_odd_refs_as_python_sends_them`, `checkup_refreshes_empty_refs_and_marks_as_python_does` |
| 1128, 1131, 9144 | `work focus` | Unreadable saved plan | decided | ledger 432 |
| 1132 | `day plan, day next, day log, day end` | Numeric calendar owner | native | `day_plan_and_next_stop_on_a_numeric_calendar_owner`, `day_log_and_end_stop_on_a_numeric_calendar_owner` |
| 1203, 1205 | `commands with terms` | Unreadable redaction rules | decided | ledger 13 |
| 1203, 1205 | `day send` | Installed terms | native | `a_plugins_own_terms_are_redacted_as_python_does` |
| 1207, 10144 | `cards publish` | Private, marked or failing cards | native | `cards_publish_of_marked_and_private_cards_matches_python`, `cards_publish_failing_cards_match_python` |
| 1212 | `day plan, day next` | Legacy task ID spans lines with terms set | missing | `standalone_planners_redact_across_legacy_line_breaks` |
| 1212 | `day next` | Saved reason spans lines with terms set | missing | `next_redacts_a_saved_multiline_reason` |
| 1231 | `work promo` | Remote model without host permission or behind a proxy | decided | ledger 421, ledger 422 |
| 1231, 1362 | `work promo, ladder list` | Plugin ladders | native | `plugin_ladder_is_used_for_promotion_validation`, `work_and_ladder_commands_use_installed_plugin_inputs` |
| 1280, 3539 | `plugin add, refresh, update` | Signed release | native | `signed_plugin_release_add_refresh_and_update_match_python` |
| 1308 | `machine split-plugin-evidence` | Installed evidence files | native | `split_moves_local_plugin_evidence_into_the_private_store` |
| 1322, 6615, 12279, 13776 | `plugin readers` | Unreadable plugin policy | decided | ledger 4 |
| 1323, 1362, 13764 | `day plan, day next` | Team settings and replacement ladder | native | `local_plugin_with_team_settings_matches_python_day_plans`, `a_replaced_ladder_plans_and_grades_as_python_does`, `a_task_home_with_a_plugin_is_planned_natively` |
| 1348, 1350, 6607, 7088 | `work project list, signals` | Prep data and visibility policy | native | `project_list_uses_the_same_merged_records`, `installed_plugin_policy_preserves_hidden_work_views` |
| 1351 | `interview` | Company knowledge and terms | native | `installed_plugin_supplies_company_knowledge_and_terms` |
| 1352, 13497 | `changes` | Changed plugin tree with replan | native | `changes_plugin_pivot_matches_python`, `changes_serves_a_changed_plugin_and_defers_a_linked_one` |
| 1353 | `plugin new` | Another plugin already installed | native | `a_second_plugin_is_created_beside_the_first` |
| 1360 | `plugin update` | Preserve other plugins | native | `signed_update_preserves_another_installed_plugin` |
| 1369 | `jobs strategy` | Team overrides target level | decided | ledger 276 |
| 1370, 5708, 14738 | `jobs strategy` | Damaged saved item or status record | decided | ledger 278 |
| 2081 | `cards next, grade` | Invalid saved card dates | decided | ledger 663 |
| 2493, 7649 | `CLI` | Non-UTF-8 argument | decided | ledger 9 |
| 2570 | `approvals list, guidance` | Unreadable receipt store | decided | ledger 77 |
| 2635, 10129 | `privacy scan` | Explicit checkout and terminal --show | native | `privacy_scan_compares_the_index_and_working_tree_of_an_explicit_checkout`, `privacy_scan_show_on_a_terminal_matches_python` |
| 3475.md:26 | `mail scan` | Invalid proxy or role | decided | ledger 99, ledger 5 |
| 4633 | `day question recheck` | Command check with sealed day file | native | `a_command_recheck_keeps_its_words_and_the_sealed_day_file` |
| 4791, 12281 | `day loop` | Review step, team hours and end time | native | `day_loop_runs_a_review_ask_step_like_python`, `day_loop_wraps_and_ends_on_a_first_pass_after_the_end_time`, `day_loop_wraps_with_team_work_hours` |
| 4857, 13513 | `review` | Populated review with task outcomes | native | `a_review_says_keep_watch_or_pivot_and_no_data` |
| 5491, 12680 | `day watch status, on` | Unreadable watcher state | decided | ledger 210 |
| 5572 | `work standup` | Terminal, stdin, saved work and non-JSON input | native | `standup_reads_each_input_from_stdin_with_python_disabled`, `work_standup_on_a_terminal_matches_python`, `work_standup_saved_work_and_input_fallback` |
| 5602, 5607 | `mail scan` | Configured accounts | native | `a_mail_scan_says_how_many_accounts_it_read` |
| 5602, 5607 | `work review-ask` | Stored events | native | `review_ask_under_a_business_grant_with_terms_matches_python` |
| 5625 | `research stale` | Corporate role | native | `teach_and_stale_research_on_a_corporate_machine_match_python` |
| 5674 | `ops install` | Missing pinned checkout | native | `a_first_install_fetches_the_pinned_commit_as_python_does` |
| 5676 | `ops run` | Accepted script | native | `a_script_runs_on_the_data_root_as_python_runs_it` |
| 5691 | `jobs choose` | Unreadable career report | decided | ledger 265 |
| 5891, 5906, 13319 | `import notion` | Damaged manifest or ambiguous fields | decided | ledger 230 |
| 5891 | `import notion` | Bundle import | native | `import_notion_matches_python` |
| 6369 | `drill speak` | Audio input | native | `drill_speak_matches_python`, `drill_speak_converts_and_discards_audio` |
| 7075, 7088 | `work project remove` | Invalid project fields | decided | ledger 451 |
| 9209 | `work project import` | Prep and saved projects | native | `work_project_import_a_data_root_file_natively`, `work_project_import_non_ascii_natively`, `work_project_import_python_values_natively`, `project_import_uses_the_https_proxy_for_sheets` |
| 9311 | `work project add` | Prep project | native | `work_project_add_normalizes_timed_prep_dates` |
| 9321 | `work project check --since` | Saved link with a line break | native | `check_since_reads_a_link_with_a_tab_and_refuses_a_line_break` |
| 9354, 9368, 14258 | `open` | Token and running server | native | `open_renews_an_expired_token` |
| 9393, 9412, 9414, 9764 | `checkup` | Readiness and update check | native | `checkup_with_an_installed_plugin_matches_python`, `checkup_on_a_corporate_machine_matches_python` |
| 9823 | `day start --update-only` with or without `--force` | Missing digest for a nonlocal plugin stops the update before a branch switch unless a recent success can be reused | decided | ledger 1195, `a_missing_plugin_digest_refuses_before_switch_and_reinstall_repairs_it` |
| 9847, 9959, 9980, 9983, 9997, 10023, 15112 | `start` | Existing setup, refresh and background options | native | `a_start_with_run_pages_off_is_like_python`, `a_start_on_a_terminal_after_a_yes_is_served`, `a_start_with_daily_settings_is_like_python` |
| 9879–9880, 9896, 9915–9917 | `day plan, day next, day log, day check, day end, day history, day render, work focus` | After `day end` and `day pm-sent`, the saved PM records stop these commands on the same day and the next day | missing | #3494, native tries with synthetic records returned 64 |
| 10071, 15128 | `work collect` | Configured sources | native | `work_collect_reads_command_sources_and_connectors`, `work_collect_reads_plugin_evidence_sources`, `work_collect_handles_odd_git_logs` |
| 10089, 12797, 12798 | `day plan` | Outlook and installed plugins | native | `a_plugin_outlook_source_is_planned_as_python_does`, `a_task_home_with_a_plugin_is_planned_natively` |
| 12210 | `draft` | Invalid saved input | decided | ledger 222 |
| 12243 | `research page` | Recorded page | native | `research_page_reads_a_recorded_page` |
| 12243 | `research page` | Host policy or unavailable route | decided | ledger 359 |
| 12279, 12281, 14214, 14392 | `work feed` | Mark and retriage | native | `empty_plugin_roster_feed_mark_and_retriage_match_python`, `team_feed_and_feed_retriage_match_python` |
| 12279, 12281 | `team, notifications, day check, decisions` | Populated stores | native | `adding_a_teammate_uses_the_business_grant`, `notifications_use_the_installed_team_priority_and_business_grant`, `day_commands_in_a_plugin_home_are_native_and_match_python`, `direct_decisions_use_saved_items_even_with_team_priority` |
| 12370, 15998 | `start, day watch` | Damaged roster | decided | ledger 168 |
| 12488 | `day plan` | Linked calendar | native | `a_subscribed_link_is_like_python` |
| 12488 | `work focus, work measure` | Empty workweek | native | `empty_week_stops_focus_but_measure_can_report_no_data` |
| 12612 | `telemetry` | Pending events and key | native | `telemetry_status_counts_pending_events_like_python`, `telemetry_status_reads_the_keychain_like_python` |
| 12679, 12680 | `day watch on` | Existing watcher | native | `day_watch_on_starts_an_enabled_but_idle_watcher`, `day_watch_on_starts_the_native_loop_once`, `day_watch_on_refuses_a_state_file_python_cannot_read` |
| 12774, 13233, 13241 | `day run, day check` | Configured day | native | `day_commands_run_natively_in_a_seeded_home`, `day_run_prefers_personal_over_team_and_team_over_plugin_defaults`, `day_commands_in_a_plugin_home_are_native_and_match_python` |
| 12790 | `day log --show` | Terminal | native | `day_log_show_in_a_terminal_matches_python` |
| 13086 | `day plan` | Outlook events | native | `day_planner_uses_a_configured_outlook_calendar` |
| 13196, 13197, 14157, 14158 | `work focus, day pm-grade, day send` | Terminal | native | `the_owner_terminal_is_served_for_the_pm_grade`, `the_terminal_form_matches_python` |
| 13196, 15424, 15500 | `day plan, day next, day end, day log, day pm-grade, day send, work focus, start` | Explicit default knowledge flag | missing | `explicit_default_knowledge_keeps_the_day_native` |
| 13196, 13605 | `work focus, work session list` | Terminal encoding cannot display output | decided | ledger 14 |
| 13211 | `day end` | Saved day and events | native | `a_day_end_with_an_empty_session_file_matches_python`, `a_first_day_end_shows_the_edited_draft_as_python_does`, `a_second_day_end_at_the_same_time_says_already_ended` |
| 13324 | `ladder` | Invalid ladder | decided | ledger 282 |
| 13334 | `backup create` | Target beginning with ~name/ | native | `backup_rejects_a_named_user_and_day_start_accepts_the_port` |
| 13376 | `day render` | Nontext summary, link or step in a saved work day | decided | `render_refuses_nontext_work_day_fields` |
| 13472, 13772 | `day send` | Confirmed send | native | `send_compares_owner_content_checks_and_unlinked_refs` |
| 13474 | `day send` | Proxy or no credential | decided | ledger 685 |
| 13511 | `metrics weekly` | Readiness counts on a corporate machine | native | `corporate_weekly_metrics_include_readiness` |
| 13539 | `indie run` | Corporate role | native | `indie_run_refuses_on_a_corporate_machine` |
| 13605, 13606 | `work session list` | Saved sessions | native | `work_session_list_includes_saved_activity_and_questions` |
| 13670, 13673 | `goals set` | Replan from saved goals | native | `owner_goal_edits_preserve_the_nearer_plan` |
| 13717 | `goals add-long-term` | Long term goal | native | `goals_add_long_term_matches_python` |
| 13717 | `goals add-long-term` | Damaged list | decided | ledger 673 |
| 13762, 13764, 13777 | `day check, day plan` | Plugins, settings and integrations | native | `a_business_grant_serves_day_and_session_commands_like_python`, `day_commands_in_a_plugin_home_are_native_and_match_python`, `a_replaced_ladder_plans_and_grades_as_python_does`, `a_plugin_outlook_source_is_planned_as_python_does`, `local_plugin_with_team_settings_matches_python_day_plans`, `a_task_home_with_a_plugin_is_planned_natively` |
| 13774 | `plugin` | Invalid settings | decided | ledger 339 |
| 13775 | `day next, day plan` | Unknown selected team | native | `a_missing_selected_team_uses_pythons_defaults` |
| 14192 | `work feed cycle` | Saved standup | native | `direct_feed_cycle_republishes_a_saved_standup` |
| 14242 | `notify open` | Unknown notification ID | native | `notify_open_of_an_unknown_id_matches_python` |
| 14242 | `notify open` | Unreadable notifications | decided | ledger 862 |
| 14503 | `day start --update-only` | Explicit serve_port | native | `backup_rejects_a_named_user_and_day_start_accepts_the_port` |
| 14673 | `plugin refresh` | Relative verifier path or Git tool override | decided | ledger 347, `signed_refresh_hands_off_uncertain_sources_and_verifiers` |
| 14819 | `work live cycle` | Opening links through a proxy | decided | ledger 439, `live_cycle_that_opens_links_through_a_proxy_hands_over_before_writing` |
| 14822 | `work standup` | Invalid saved input | decided | ledger 737 |
| 14849, 14850, 15033 | `jobs levels` | Shared page proxy parser accepts a port with a sign | native | `a_proxy_port_int_reads_is_not_refused` |
| 15015 | `start` | Replan after a ladder change or plugin removal | native | `a_replan_change_is_served_like_python` |
| 15057 | `machine` | Invalid role | decided | ledger 5 |
| 15111 | `start` | Terms match output | native | `a_start_with_run_pages_off_and_no_work_redacts_its_lines_like_python`, `a_start_with_run_pages_off_redacts_its_lines_like_python` |
| 15135 | `start, day plan` | Ambiguous Graph address | decided | ledger 212, `all_graph_addresses_are_checked_before_any_calendar_command` |
| 15500 | `day plan` | Malformed impact fields used by day send | native | `day_plan_ignores_malformed_send_impact_fields` |
| 15424 | `day log, day send` | Knowledge flag outside 0 and 1 | decided | ledger 971, `non_flag_knowledge_values_are_handed_over` |
| 15495, 16117 | `work task` | Link input | native | `work_task_reads_every_link_as_python_does` |
| 15500 | `day send` | Malformed impact records and nontext values | native | `day_send_names_an_impact_record_python_stops_on`, `day_send_prints_an_impact_that_is_not_text_as_python_does` |
| 15525 | `work live status` | Decimal and date pulls | native | `live_status_binds_odd_pulls_as_python_does`, `live_status_names_a_date_in_a_pull_with_no_direct_cycle` |
| 15526 | `work live status` | Invalid file | decided | ledger 839 |
| 15621 | `start` | Dated PM draft, sent record or send marker | missing | `start_accepts_dated_pm_records` |
| 15625 | `start` | Damaged saved state | decided | ledger 984 |
| 15641 | `day watch once` | Saved evidence and marked events | native | `a_turn_with_no_work_keeps_a_marked_event_like_python`, `a_turn_with_no_work_reads_kept_evidence_alone_like_python` |
| 15656 | `day watch once` | Invalid quiet hours | native | `watcher_names_invalid_quiet_hours` |
| 15669 | `day next, day plan, day log, day end` | Two byte order marks on task file | decided | ledger 970, `two_marks_on_the_task_list_hand_over_before_a_write` |
| 15678 | `day handoff` | Invalid handoff file | decided | ledger 105 |
| 15679 | `start` | Pages off and handoff present | native | `a_start_with_pages_off_shows_the_handoff_before_today` |
| 15797, 15798, 17187, 17188, 17437, 17441 | `work collect` | Damaged saved inputs | decided | ledger 414, ledger 413 |
| 15932, 16002 | `start` | Existing roster | native | `start_uses_personal_then_team_then_plugin_hours`, `startup_collects_an_ended_meeting_with_a_saved_team` |
| 16054 | `day plan, day next` | ISO date forms | native | `day_plan_and_day_next_read_every_saved_due_as_python_does` |
| 16054 | `day log, start` | Compact and ISO week due dates with either startup refresh mode | missing | `saved_due_dates_keep_the_python_log_on_start_and_day_log` |
| 16165 | `start, day watch` | Invalid calendar owner | decided | ledger 1047 |
| 16634 | `day watch` | Null evidence time | decided | ledger 206 |
| 17444, 17447 | `work project` | Damaged records | decided | ledger 451, ledger 452 |
