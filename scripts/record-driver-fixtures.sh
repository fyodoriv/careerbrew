#!/usr/bin/env bash
# rust-tooling: builds native tests to replay pinned fixtures.
# Sourced by step-oracle.sh for the hosted recording job.

driver_fixture_matches() {
    local expected=$1 recorded=$2 scratch=$3 filter
    if cmp -s "$expected" "$recorded"; then
        echo "$expected: unchanged"
        return
    fi
    case "$expected" in
        */day_log.json)
            # The report carries the file clock. The Rust HTTP replay
            # already compares every response byte except this value.
            filter='.cases[].view |= sub("\"updated_at\": \"[0-9-]+T[0-9:]+[+-][0-9:]+\""; "\"updated_at\": \"<file clock>\"")'
            ;;
        */web_inbox.json|*/web_inbox_group_after_dismiss.json)
            # Keep the existing JSON layout. Embedded HTTP bodies and
            # saved file strings still have to match byte for byte.
            filter=.
            ;;
        *) return 1 ;;
    esac
    [[ -f $recorded ]] || return 1
    jq -ceS "$filter" "$expected" > "$scratch/fixture-expected" &&
        jq -ceS "$filter" "$recorded" > "$scratch/fixture-recorded" &&
        cmp -s "$scratch/fixture-expected" "$scratch/fixture-recorded" || return 1
    echo "$expected: unchanged answers; kept committed fixture layout and clock"
}

record_driver_fixtures() (
    local pin=$1 scratch=$2 reference="$2/reference" driver file changed=false
    local out="${RUNNER_TEMP:?}/step-answers" watch_zone
    local cli=crates/cbcli/tests/fixtures day=crates/day/tests/fixtures
    local web=crates/web/tests/fixtures
    mkdir "$reference"
    git archive "$pin" -- . ':!private/**' ':!data/**' ':!**/private/**' ':!**/data/**' |
        tar -x -C "$reference"
    # Some drivers archive an older application revision. Give Git access
    # to those objects from the scratch checkout without copying the tree.
    git init -q "$reference"
    git rev-parse --path-format=absolute --git-path objects > "$reference/.git/objects/info/alternates"
    git -C "$reference" update-ref HEAD "$pin"
    git -C "$reference" apply --unidiff-zero "$PWD/scripts/oracle-jobs-search.patch"
    uv sync --locked --no-dev --quiet --directory "$reference"
    watch_zone=$(jq -er .zone "$cli/watch_loop.json")

    local -a drivers=(
        "day_end $cli/day_end.json"
        "day_plugin $cli/day_plugin.json"
        "day_watch_loop $cli/watch_loop.json"
        "record_day_log $cli/day_log.json $day/log_detail.json $day/log_parts.json $day/pm_report.json"
        "record_day_send $cli/day_send.json"
        "record_jobs_search $web/jobs_search.json"
        "profession_web $web/profession.json"
        "record_profession $web/profession-check.json"
        "record_web_inbox $cli/web_inbox.json $cli/web_inbox_group_after_dismiss.json"
        "record_web_pm_send $cli/web_pm_send.json"
    )
    local -a files
    for driver in "${drivers[@]}"; do
        read -r -a files <<< "$driver"
        for file in "${files[@]:1}"; do
            rm -f "$reference/$file"
        done
        (
            cd "$reference"
            # datetime.astimezone() reads the process zone at startup.
            if [[ ${files[0]} == day_watch_loop ]]; then export TZ="$watch_zone"; fi
            "$reference/.venv/bin/python" -B -s "tests/oracles/${files[0]}.py"
        ) || { echo "${files[0]}: recorder failed" >&2; changed=true; continue; }
        for file in "${files[@]:1}"; do
            if ! driver_fixture_matches "$file" "$reference/$file" "$scratch"; then
                echo "$file: missing or changed" >&2
                changed=true
                if [[ -f $reference/$file ]]; then
                    check_answer "$reference/$file"
                    mkdir -p "$out"
                    cp "$reference/$file" "$out/"
                fi
            fi
        done
    done
    CB_WEB_RECORD_FILE="$scratch/web-answers.json" scripts/web-oracle.sh record
    if cmp -s "$scratch/web-answers.json" xtask/tests/fixtures/oracle/web.json; then
        echo 'xtask/tests/fixtures/oracle/web.json: unchanged'
    else
        echo 'xtask/tests/fixtures/oracle/web.json: missing or changed' >&2
        changed=true
    fi
    if [[ $changed == true ]]; then
        touch "$scratch/driver-mismatch"
        if compgen -G "$out/*.json" > /dev/null; then
            echo 'changed=true' >> "${GITHUB_OUTPUT:?}"
        fi
    fi
)

replay_driver_fixtures() {
    local scratch=$1 crate suite filter binary
    local -a picks=(
        'careerbrew-cli day_end a_first_day_end_is_native_and_matches_python'
        'careerbrew-cli day_plugin day_commands_in_a_plugin_home_are_native_and_match_python'
        'careerbrew-cli day_log day_log_is_native_and_matches_python'
        'careerbrew-cli day_log api_daylog_is_native_and_matches_python'
        'careerbrew-cli step_day_send the_recorded_runs_print_write_and_log_as_python_does'
        'careerbrew-cli watch_loop work_hours_and_waits_are_pythons'
        'careerbrew-cli watch_loop twenty_turns_with_work_need_no_python'
        'careerbrew-cli web_inbox every_recorded_case_answers_writes_and_logs_as_python'
        'careerbrew-cli web_inbox dismiss_all_skips_a_member_dismissed_while_waiting'
        'careerbrew-cli web_pm_send the_recorded_cases_answer_send_write_and_log_as_python_does'
        'careerbrew-day log_detail'
        'careerbrew-day log_parts'
        'careerbrew-day pm_report'
        'careerbrew-web jobs_search the_command_center_answers_like_python_or_forwards'
        'careerbrew-web profession profession_routes_answer_as_python_does'
        'careerbrew-web profession_parity profession_replies_match_python_and_only_new_searches_spawn_a_reader'
    )
    local pick
    for pick in "${picks[@]}"; do
        read -r crate suite filter <<< "$pick"
        cargo test --locked --no-run -p "$crate" --test "$suite" --message-format=json-render-diagnostics > "$scratch/driver-built"
        binary=$(jq -er --arg name "$suite" 'select(.reason == "compiler-artifact" and .target.name == $name and .profile.test) | .executable' "$scratch/driver-built")
        if [[ -n $filter ]]; then
            without_live_cli "fixture-$suite" "$binary" --exact "$filter" | tee "$scratch/driver-replay"
            grep -Fq "test $filter ... ok" "$scratch/driver-replay"
        else
            without_live_cli "fixture-$suite" "$binary" | tee "$scratch/driver-replay"
            grep -Eq '[1-9][0-9]* passed; 0 failed' "$scratch/driver-replay"
        fi
    done
    without_live_cli web-driver scripts/web-oracle.sh replay
}
