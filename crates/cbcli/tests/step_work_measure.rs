//! Native command contract for "work.measure" (US-3159) and "work.brief", "work.start" (US-3160).
mod common;

use careerbrew_cli::steps::{
    work_measure::{archive_reader, guards},
    work_measure_chats::{Archive, Window, BAD},
};
use common::{observe, prepare_setup, strict, Setup, Side};
use serde_json::{json, Value};

#[test]
fn runtime_group_table_matches_the_feature_inventory() {
    use careerbrew_cli::steps::work_measure_surface::GROUPS;
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(repo.join("docs/feature-inventory.md")).unwrap();
    let inventory = text.split_once("## By workflow").unwrap().1;
    let groups: Vec<_> = inventory
        .split("<a name=\"")
        .skip(1)
        .map(|section| {
            let (id, section) = section.split_once('"').unwrap();
            let members = section
                .lines()
                .filter(|line| {
                    ["Actions", "Web views", "Skills", "Agent commands"]
                        .iter()
                        .any(|kind| line.starts_with(&format!("- **{kind}**")))
                })
                .flat_map(|line| line.split('`').skip(1).step_by(2))
                .filter(|name| {
                    name.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || b"./_-".contains(&byte)
                    })
                })
                .collect::<Vec<_>>();
            (id, members)
        })
        .collect();
    assert_eq!(groups.len(), GROUPS.len());
    for ((documented, members), (runtime, mapped)) in groups.iter().zip(GROUPS) {
        assert_eq!((documented, members.as_slice()), (runtime, *mapped));
    }
    let report = measure(&fixture());
    let surface = &report["surface"];
    assert_eq!(surface["commands"], 1);
    assert_eq!(surface["groups"].as_u64(), Some(groups.len() as u64));
    assert!(surface["actions"].as_u64().unwrap() > surface["commands"].as_u64().unwrap());
}

#[test]
fn runner_guard_is_red_above_twenty_five_percent() {
    for (minutes, red) in [(125, 0), (126, 1)] {
        let mut report = json!({"runner_minutes_per_merge":minutes});
        guards(&mut report, &json!({"runner_minutes_per_merge":100}));
        assert_eq!(
            report["runner_minutes_over_start_percent"].as_f64(),
            Some(f64::from(minutes - 100))
        );
        assert_eq!(report["runner_guard_red"], red);
    }
}

#[test]
fn fractional_runner_minutes_respect_the_exact_quarter_boundary() {
    let saved = json!({"runner_minutes_per_merge":1.2});
    for (minutes, change, red) in [(1.5, 25.0, 0), (1.512, 26.0, 1)] {
        let mut report = json!({"runner_minutes_per_merge":minutes});
        guards(&mut report, &saved);
        assert_eq!(report["runner_guard_red"], red);
        assert!(
            (report["runner_minutes_over_start_percent"]
                .as_f64()
                .unwrap()
                - change)
                .abs()
                < 1e-10
        );
    }
}

#[test]
fn invalid_cost_cannot_clear_the_size_guard() {
    let mut report = json!({"cost_per_merge":-1,"lines_per_merge":80});
    guards(
        &mut report,
        &json!({"cost_per_merge":10,"lines_per_merge":100}),
    );
    assert_eq!(report["cost_guard_red"], "no data");
}

#[test]
fn lower_cost_fails_when_change_size_drops_twenty_one_percent() {
    let saved = json!({"cost_per_merge":10,"lines_per_merge":100});
    for (lines, red) in [(79, 1), (80, 0)] {
        let mut report = json!({"cost_per_merge":9,"lines_per_merge":lines});
        guards(&mut report, &saved);
        assert_eq!(report["cost_guard_red"], red);
    }
}

fn check_line(step: i64, mut report: Value, expected: Value, reasons: &[&str]) {
    careerbrew_cli::steps::work_measure_success::check(step, &mut report);
    assert_eq!(report["success_red"], expected, "{report}");
    if reasons.is_empty() {
        assert!(report.get("success_red_reason").is_none());
    }
    for reason in reasons {
        assert!(
            report["success_red_reason"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{report}"
        );
    }
}

#[test]
fn step_five_counts_only_goals_outside_the_plan() {
    for (share, days, expected, reasons) in [
        (json!(40.0), 7, json!(0), &[][..]),
        (json!(39.9), 7, json!(1), &["goal_percent_without_rebuild"]),
        (json!(20), 7, json!(1), &["goal_percent_without_rebuild"]),
        (
            json!("no data"),
            7,
            json!("no data"),
            &["goal_percent_without_rebuild"],
        ),
        (json!(40), 6, json!(1), &["days"]),
    ] {
        check_line(
            5,
            json!({"goal_percent":90,"goal_percent_without_rebuild":share,"days":days}),
            expected,
            reasons,
        );
    }
}

#[test]
fn step_seven_checks_both_unrounded_limits() {
    for (cost, bad, days, expected, reasons) in [
        (4.50, 18.2, 14, json!(0), &[][..]),
        (4.50, 18.21, 14, json!(1), &["bad_merge_percent"]),
        (4.51, 18.2, 14, json!(1), &["cost_per_merge"]),
        (4.50, 18.2, 13, json!(1), &["days"]),
        (
            -1.0,
            f64::INFINITY,
            14,
            json!("no data"),
            &["cost_per_merge", "bad_merge_percent"],
        ),
    ] {
        check_line(
            7,
            json!({"cost_per_merge":cost,"bad_merge_percent":bad,"days":days}),
            expected,
            reasons,
        );
    }
}

#[test]
fn step_twelve_requires_two_files_even_with_no_repeat_topics() {
    for (topics, files, days, expected, reasons) in [
        (0, json!(2), 28, json!(0), &[][..]),
        (0, json!(1), 28, json!(1), &["score_files"]),
        (0, Value::Null, 28, json!("no data"), &["score_files"]),
        (1, json!(2), 28, json!(1), &["taught_twice"]),
        (0, json!(2), 27, json!(1), &["days"]),
        (1, Value::Null, 27, json!(1), &["taught_twice", "days"]),
    ] {
        check_line(
            12,
            json!({"taught_twice":topics,"score_files":files,"days":days}),
            expected,
            reasons,
        );
    }
}

fn deploy(home: &common::Home, step: u8) {
    seed(home,"work/measure/merges.json",&json!([{"step":step,"day":"2026-12-01","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1796126400}]).to_string());
}

fn step_report(home: &common::Home, step: &str, repo: Option<&std::path::Path>) -> Value {
    let mut command = common::native_command(home, &["work", "measure", "--step", step, "--json"]);
    if let Some(path) = repo {
        command.env("CAREERBREW_NATIVE_REPO", path);
    }
    let output = command.output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn step_seven_flags_a_repaired_merge_even_without_cost() {
    let home = fixture();
    deploy(&home, 7);
    let dir = review_history("feat: sample #42 (#90)");
    git(
        dir.path(),
        &["commit", "--allow-empty", "-m", "fix: repair #42 (#91)"],
    );
    git(
        dir.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let report = step_report(&home, "7", Some(dir.path()));
    assert_eq!(report["bad_merge_percent"], 50.0);
    assert_eq!(report["success_red"], 1);
    assert!(report["success_red_reason"]
        .as_str()
        .unwrap()
        .contains("bad_merge_percent"));
}

#[test]
fn other_reports_keep_their_shape() {
    let home = fixture();
    for report in [measure(&home), step_report(&home, "2", None)] {
        for field in ["success_red", "success_red_reason", "repeat_answers"] {
            assert!(report.get(field).is_none());
        }
    }
}

fn study_home(work: &[u32], study: &[u32], repeats: u32, right: u32) -> common::Home {
    let home = fixture();
    deploy(&home, 3);
    let starts = work
        .iter()
        .map(|day| format!("{}\n", json!({"day":739950+day,"result":1})))
        .collect::<String>();
    seed(&home, "work/measure/starts.jsonl", &starts);
    let lessons = study
        .iter()
        .map(|&day| {
            let subject = if day <= repeats + 1 || day > 15 {
                1
            } else {
                day
            };
            let outcome = if day <= right + 1 {
                "confirmed"
            } else {
                "not-yet"
            };
            let lesson = json!({
                "at":format!("2026-12-{day:02}T16:00:00Z"), "kind":"lesson",
                "ref":subject.to_string(), "outcome":outcome
            });
            format!("{lesson}\n")
        })
        .collect::<String>();
    seed(&home, "teach/steps.jsonl", &lessons);
    home
}

#[test]
fn step_three_text_names_the_failed_target() {
    let work = (1..=14).collect::<Vec<_>>();
    for (right, expected) in [
        (4, "repeat_right_percent 80.0\nstudy_days 10\nsuccess_red 0"),
        (
            3,
            concat!(
                "repeat_right_percent 60.0\nstudy_days 10\nsuccess_red 1\n",
                "success_red_reason repeat_right_percent 60, needs 80 or more"
            ),
        ),
    ] {
        let home = study_home(&work, &work[..10], 5, right);
        let output = common::native_command(&home, &["work", "measure", "--step", "3"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        let mut excerpt = text
            .lines()
            .filter(|line| {
                line.starts_with("repeat_answers ")
                    || line.starts_with("repeat_right_percent ")
                    || line.starts_with("study_days ")
                    || line.starts_with("success_red")
            })
            .collect::<Vec<_>>();
        excerpt.sort_unstable();
        assert_eq!(excerpt.join("\n"), format!("repeat_answers 5\n{expected}"));
    }
}

#[test]
fn step_three_freezes_lessons_and_answers_after_fourteen_starts() {
    let work = (1..=20).collect::<Vec<_>>();
    for count in [9, 10] {
        let study = (1..=count).chain(16..=20).collect::<Vec<_>>();
        let report = step_report(&study_home(&work, &study, 5, 4), "3", None);
        assert_eq!(report["days"], 20);
        assert_eq!(report["study_days"], count);
        assert_eq!(report["repeat_answers"], 5);
        assert_eq!(report["repeat_right_percent"], 80.0);
        assert_eq!(report["success_red"], u8::from(count == 9));
        if count == 9 {
            assert!(report["success_red_reason"]
                .as_str()
                .unwrap()
                .contains("study_days 9, needs 10 or more"));
        } else {
            assert!(report.get("success_red_reason").is_none());
        }
    }
}

#[test]
fn step_three_needs_work_dates_and_enough_right_repeats() {
    let study = (1..=10).collect::<Vec<_>>();
    let work = (1..=14).collect::<Vec<_>>();
    let gap = (1..=15).filter(|&day| day != 4).collect::<Vec<_>>();
    for (dates, repeats, right, reason) in [
        (&work[..], 5, 4, ""),
        (&gap[..], 5, 4, "study_days"),
        (&work[..], 4, 4, "repeat_answers"),
        (&work[..], 5, 3, "repeat_right_percent"),
        (&work[..13], 5, 4, "days"),
        (&work[..], 0, 0, "repeat_answers"),
    ] {
        let report = step_report(&study_home(dates, &study, repeats, right), "3", None);
        assert_eq!(report["repeat_answers"], repeats);
        assert_eq!(report["success_red"], u8::from(!reason.is_empty()));
        if !reason.is_empty() {
            assert!(
                report["success_red_reason"]
                    .as_str()
                    .unwrap()
                    .contains(reason),
                "{report}"
            );
        }
    }
}

#[test]
fn step_three_distinguishes_unreadable_records_from_zero_repeats() {
    let home = fixture();
    deploy(&home, 3);
    seed(&home, "teach/steps.jsonl", "{broken\n");
    let report = step_report(&home, "3", None);
    assert_eq!(report["repeat_answers"], "no data");
    assert_eq!(report["success_red"], "no data");
    assert!(report["success_red_reason"]
        .as_str()
        .unwrap()
        .contains("repeat_answers"));
}

fn seed_drills(home: &common::Home) {
    let rows = (1..=3)
        .map(|day| {
            let row = json!({
                "at":format!("2026-12-{day:02}T16:00:00Z"), "item":"ai-debug-rag-1",
                "topic":"ai debugging", "owner_grade":true, "graded_by":"self", "rating":"good"
            });
            format!("{row}\n")
        })
        .collect::<String>();
    seed(home, "tutor/attempts.jsonl", &rows);
}

#[test]
fn unreadable_starts_withhold_the_entire_study_window() {
    let work = (1..=14).collect::<Vec<_>>();
    let home = study_home(&work, &[1, 16, 17, 18, 19, 20], 0, 0);
    seed_drills(&home);
    assert_eq!(step_report(&home, "3", None)["repeat_answers"], 2);
    seed(&home, "work/measure/starts.jsonl", "{broken\n");
    let report = step_report(&home, "3", None);
    assert_eq!(report["days_reason"], "could not read work starts");
    for key in [
        "days",
        "study_days",
        "repeat_answers",
        "repeat_right_percent",
    ] {
        assert_eq!(report[key], "no data", "{key}");
        assert_eq!(report[format!("{key}_reason")], report["days_reason"]);
    }
    assert_eq!(report["success_red"], "no data");
}

#[test]
fn partial_drills_cannot_decide_but_complete_work_days_can() {
    for days in [14, 13] {
        let home = study_home(&(1..=days).collect::<Vec<_>>(), &[], 0, 0);
        seed_drills(&home);
        seed(&home, "teach/steps.jsonl", "{broken\n");
        let report = step_report(&home, "3", None);
        assert_eq!(report["study_days"], 3);
        if days == 14 {
            assert_eq!(report["success_red"], "no data");
            assert!(report["success_red_reason"]
                .as_str()
                .unwrap()
                .contains("study_days (could not read lesson steps)"));
        } else {
            assert_eq!(report["success_red"], 1);
            assert_eq!(report["success_red_reason"], "days 13, needs 14 or more");
        }
    }
}

#[test]
fn step_seven_calendar_days_survive_unreadable_starts() {
    let home = fixture();
    seed(&home, "work/measure/starts.jsonl", "{broken\n");
    for (day, days, expected, reasons) in [
        (16, 14, json!(0), &[][..]),
        (17, 13, json!(1), &["days 13, needs 14 or more"]),
    ] {
        let merge = json!([{
            "step":7, "day":format!("2026-12-{day}"), "inside":true,
            "commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "merged_at":1796126400 + (day - 1) * 86400
        }]);
        seed(&home, "work/measure/merges.json", &merge.to_string());
        let report = step_report(&home, "7", None);
        assert_eq!(report["days"], days);
        assert_eq!(report["days_reason"], "could not read work starts");
        check_line(
            7,
            json!({
                "days":report["days"], "days_reason":report["days_reason"],
                "cost_per_merge":4.50, "bad_merge_percent":18.2
            }),
            expected,
            reasons,
        );
    }
}

#[test]
fn step_seven_ignores_an_incomplete_repair_share() {
    check_line(
        7,
        json!({"days":14,"cost_per_merge":4.5,"bad_merge_percent":50,
        "bad_merge_percent_reason":"incomplete history"}),
        json!("no data"),
        &["bad_merge_percent (incomplete history)"],
    );
}

fn cost_per_merge(
    window: Window,
    count: u64,
    read: impl Fn(&[&str]) -> Option<Value>,
) -> Option<f64> {
    if count == 0 {
        return None;
    }
    Archive::load(window, None, true, |args| read(args).ok_or(BAD))
        .ok()?
        .cost_per_merge(count)
        .ok()
}

fn freeze(
    window: Window,
    recent: Window,
    read: impl Fn(&[&str]) -> Option<Value>,
) -> Option<(f64, Value)> {
    Archive::load(window, Some(recent), false, |args| read(args).ok_or(BAD))
        .ok()?
        .freeze()
        .ok()
}

fn current(window: Window, cohort: &Value, read: impl Fn(&[&str]) -> Option<Value>) -> Option<f64> {
    Archive::load(window, None, false, |args| read(args).ok_or(BAD))
        .ok()?
        .current(cohort)
        .ok()?
        .percent
        .ok()
}

const FIRST: &str = "2026-01-05";
const LAST: &str = "2026-01-06";

fn quote(cost: u64, context: u64, ordinal: u64, timestamp: &str) -> Value {
    json!({"cost":{"microdollars":cost},"has_cost":true,
            "cache_creation_input_tokens":0,"cache_read_input_tokens":1000,
            "input_tokens":context - 1000,"message_ordinal":ordinal,"timestamp":timestamp})
}

fn batch() -> Value {
    json!({"results":[{"requested_id":"fixture","exit_code":0,"usage":{
        "has_cost":true, "cost_source":"computed", "breakdown_count":3,
        "breakdown":[
            quote(30, 150_000, 1, "2026-01-05T01:00:00Z"),
            quote(10, 150_001, 2, "2026-01-06T01:00:00Z"),
            quote(400, 200_000, 3, "2026-01-07T01:00:00Z")
        ]
    }}]})
}

#[test]
fn archive_note_neither_hides_success_nor_excuses_failure() {
    for (exit, broken) in [(0, false), (0, true), (69, false)] {
        let mut home = fixture();
        common::with_env(&mut home, common::UNMARKED, "1");
        let mut answer = batch();
        for row in answer["results"][0]["usage"]["breakdown"]
            .as_array_mut()
            .unwrap()
        {
            row["timestamp"] = json!("2026-12-10T12:00:00Z");
        }
        answer["results"][0]["usage"]["breakdown"][2]["has_cost"] = json!(false);
        answer["results"][0]["usage"]["breakdown"][2]["input_tokens"] = json!(0);
        let long_list = if broken { "{" } else { r#"{"sessions":[]}"# };
        let script = format!(
            r#"
if [ {exit} -eq 69 ] && [ ! -f "$HOME/retried" ]; then
  if [ ! -f "$HOME/first-call" ]; then
    echo "$*" > "$HOME/first-call"
    echo 'cannot reach server' >&2
    exit 69
  fi
  read -r first < "$HOME/first-call"
  [ "$first" = "$*" ] || {{ echo '{{}}'; exit 0; }}
  : > "$HOME/retried"
fi
case "$*" in
  *--min-messages*) echo '{long_list}' ;;
  *--max-messages*) echo '{{"sessions":[{{"id":"fixture","message_count":2}}]}}' ;;
  *) echo '{answer}'; exit 0 ;;
esac
echo 'Excluded at least 1 child sessions by default. Use --include-children to include them.' >&2
exit 0"#
        );
        common::fake_tools(&mut home, &[("agentsview", &script)]);
        let dir = tempfile::tempdir().unwrap();
        let receipt = json!({"counter":"s29","from":"2026-11-30","through":"2026-12-27",
            "repos":["example/tool"],"complete":true,"merged":1,
            "changes":[{"repo":"example/tool","pr":1,"parent":"a".repeat(40),"commit":"b".repeat(40)}]});
        std::fs::write(
            dir.path().join("delivered-changes.json"),
            receipt.to_string(),
        )
        .unwrap();
        let args = [
            "work",
            "measure",
            "--save-baseline",
            dir.path().to_str().unwrap(),
            "--json",
        ];
        let output = common::native_command(&home, &args).output().unwrap();
        assert!(output.status.success());
        for stream in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains("Excluded"));
        }
        let saved: Value = serde_json::from_slice(&output.stdout).unwrap();
        let metrics = &saved["baseline"]["metrics"];
        if !broken {
            assert_eq!(metrics["cost_per_merge"], 0.00004);
            assert_eq!(metrics["unpriced_chats"], 1);
            assert_eq!(metrics["unpriced_token_percent"], 100_000.0 / 301_001.0);
            assert_eq!(measure(&home)["baseline"]["metrics"], *metrics);
            let text = common::native_command(&home, &args[..4]).output().unwrap();
            assert!(text.status.success());
            let text = String::from_utf8(text.stdout).unwrap();
            assert!(text.contains("unpriced_chats 1"));
            assert!(text.contains("unpriced_token_percent 0.33"));
        } else {
            assert_eq!(metrics["cost_per_merge"], "no data");
            assert_eq!(saved["cost_per_merge_reason"], BAD);
            let text = common::native_command(&home, &args[..4]).output().unwrap();
            assert!(text.status.success());
            let text = String::from_utf8(text.stdout).unwrap();
            assert!(text.contains("unpriced_chats no data\n"));
            assert!(text.contains("unpriced_token_percent no data\n"));
        }
    }
}

#[test]
fn busy_viewer_can_recover_after_three_attempts() {
    use std::time::Duration;
    let mut home = fixture();
    common::fake_tools(
        &mut home,
        &[(
            "agentsview",
            r#"
echo call >> "$0.calls"
if [ "$(wc -l < "$0.calls")" -le 3 ]; then exit 69; fi
echo '{"sessions":[]}'"#,
        )],
    );
    let program = home._dir.path().join("fake-bin/agentsview");
    let read = archive_reader(
        Some(program),
        Duration::from_secs(3),
        Duration::from_millis(20),
    );
    assert_eq!(read(&["session", "list"]), Ok(json!({"sessions":[]})));
}

#[test]
fn viewer_that_cannot_start_returns_a_command_error() {
    use std::time::Duration;
    let file = tempfile::NamedTempFile::new().unwrap();
    let read = archive_reader(
        Some(file.path().to_owned()),
        Duration::from_secs(3),
        Duration::from_millis(20),
    );
    assert_eq!(read(&["session", "list"]), Err(BAD));
}

#[test]
fn archive_limits_permanent_failures_and_stops_a_hanging_viewer() {
    use std::time::{Duration, Instant};
    for (action, expected_calls) in [
        ("exit 1", Some(3)),
        ("echo '{'", Some(1)),
        ("exit 69", None),
        ("exec /bin/sleep 10", None),
    ] {
        let mut home = fixture();
        let script = format!(
            r#"
echo call >> "$0.calls"
echo 'Excluded at least 1 child sessions by default. Use --include-children to include them.' >&2
{action}"#
        );
        common::fake_tools(&mut home, &[("agentsview", &script)]);
        let program = home._dir.path().join("fake-bin/agentsview");
        let limit = if expected_calls.is_some() {
            Duration::from_secs(4)
        } else {
            Duration::from_millis(250)
        };
        let start = Instant::now();
        let calls = program.with_extension("calls");
        let read = archive_reader(Some(program), limit, Duration::from_millis(20));
        let reason = read(&["session", "list"]).unwrap_err();
        if let Some(count) = expected_calls {
            assert_eq!(reason, BAD);
            assert_eq!(
                std::fs::read_to_string(calls).unwrap().lines().count(),
                count
            );
        } else {
            assert_eq!(
                reason,
                "chat archive did not finish in time. Wait a few minutes and retry"
            );
            assert!(start.elapsed() >= limit);
            assert_eq!(read(&["session", "list"]).unwrap_err(), reason);
        }
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}

#[test]
fn recent_week_pricing_includes_chats_with_no_priced_calls() {
    let window = (FIRST.parse().unwrap(), LAST.parse().unwrap());
    let next = "2026-01-07".parse().unwrap();
    for extra in [0, 1] {
        let archive = Archive::load(window, Some((next, next)), false, |args| {
            if args[1] == "list" {
                return Ok(json!({"sessions":[{"id":"fixture","message_count":150},
                    {"id":"second","message_count":150}]}));
            }
            let mut data = batch();
            let mut second = data["results"][0].clone();
            second["requested_id"] = json!("second");
            let recent = &mut second["usage"]["breakdown"][2];
            recent["has_cost"] = json!(false);
            recent["input_tokens"] = json!(9_000 + extra);
            data["results"][0]["usage"]["breakdown"][2]["input_tokens"] = json!(189_000);
            data["results"].as_array_mut().unwrap().push(second);
            Ok(data)
        })
        .unwrap();
        if extra == 0 {
            assert_eq!(archive.freeze().unwrap().0, 25.0);
        } else {
            let reason = archive.freeze().unwrap_err();
            assert!(reason.contains("5%") && reason.contains("last seven days"));
        }
    }
}

#[test]
fn partial_pricing_excludes_both_sides_and_checks_the_period() {
    let window = (FIRST.parse().unwrap(), LAST.parse().unwrap());
    for extra in [0, 1] {
        let mut data = batch();
        let rows = &mut data["results"][0]["usage"]["breakdown"];
        rows[1]["input_tokens"] = json!(229_000);
        rows[2] = quote(400, 20_000, 3, "2026-01-06T03:00:00Z");
        rows[2]["has_cost"] = json!(false);
        rows[2]["output_tokens"] = json!(extra);
        let archive = Archive::load(window, Some(window), true, |args| {
            if args[1] == "usage-batch" {
                Ok(data.clone())
            } else if args.contains(&"--max-messages") {
                Ok(json!({"sessions":[]}))
            } else {
                Ok(json!({"sessions":[{"id":"fixture","message_count":150}]}))
            }
        })
        .unwrap();
        if extra == 0 {
            assert_eq!(archive.cost_per_merge(2), Ok(0.00002));
            let (share, ids) = archive.freeze().unwrap();
            assert_eq!(share, 25.0);
            assert_eq!(archive.current(&ids).unwrap().percent, Ok(25.0));
        } else {
            assert!(archive.cost_per_merge(2).unwrap_err().contains("5%"));
            assert!(archive.freeze().unwrap_err().contains("5%"));
        }
    }
}

#[test]
fn short_chats_count_toward_the_period_limit() {
    let window = (FIRST.parse().unwrap(), LAST.parse().unwrap());
    let archive = Archive::load(window, Some(window), true, |args| {
        if args[1] == "list" {
            return if args.contains(&"--max-messages") {
                Ok(json!({"sessions":[{"id":"short","message_count":2}]}))
            } else {
                Ok(json!({"sessions":[{"id":"fixture","message_count":150}]}))
            };
        }
        let mut data = batch();
        if args.contains(&"short") {
            data["results"][0]["requested_id"] = json!("short");
            let rows = &mut data["results"][0]["usage"]["breakdown"];
            rows[0]["has_cost"] = json!(false);
            rows[1]["has_cost"] = json!(false);
        }
        Ok(data)
    })
    .unwrap();
    assert!(archive.cost_per_merge(1).unwrap_err().contains("5%"));
    assert!(archive.freeze().unwrap_err().contains("5%"));
}

#[test]
fn cost_uses_short_chats_too_and_only_calls_in_the_delivery_window() {
    let window = (FIRST.parse().unwrap(), LAST.parse().unwrap());
    let read = |args: &[&str]| {
        if args[1] == "list" {
            if args.contains(&"--min-messages") {
                return Some(json!({"sessions":[]}));
            }
            assert!(args
                .windows(2)
                .any(|pair| pair == ["--max-messages", "149"]));
            assert!(!args.contains(&"--include-children"));
            return Some(json!({"sessions":[{"id":"fixture","message_count":3}]}));
        }
        assert!(args.ends_with(&["--", "fixture"]));
        Some(batch())
    };
    // 40 microdollars for two deliveries. The next day's 400 do not count.
    let cost = cost_per_merge(window, 2, read).unwrap();
    assert_eq!(cost, 0.00002);
    let mut report = json!({"cost_per_merge":cost,"lines_per_merge":80});
    let start = json!({"cost_per_merge":0.00003,"lines_per_merge":100});
    guards(&mut report, &start);
    assert_eq!(report["cost_guard_red"], 0);
    report["lines_per_merge"] = json!(79);
    guards(&mut report, &start);
    assert_eq!(report["cost_guard_red"], 1);
    assert_eq!(cost_per_merge(window, 0, |_| panic!("no deliveries")), None);
    assert_eq!(
        cost_per_merge(window, 2, |args| {
            let mut value = read(args)?;
            if args[1] == "usage-batch" {
                value["results"][0]["usage"]["breakdown_count"] = json!(4);
            }
            Some(value)
        }),
        None
    );
}

#[test]
fn an_empty_chat_adds_zero_but_unpriced_or_broken_usage_stops_cost() {
    let window = (FIRST.parse().unwrap(), LAST.parse().unwrap());
    let read = |args: &[&str]| {
        if args[1] == "list" {
            if args.windows(2).any(|p| p == ["--min-messages", "150"]) {
                return Some(json!({"sessions":[]}));
            }
            return Some(json!({"sessions":[{"id":"fixture","message_count":3},
                {"id":"quiet","message_count":0}]}));
        }
        let mut usage = batch();
        usage["results"].as_array_mut().unwrap().push(json!({
            "requested_id":"quiet","exit_code":3
        }));
        Some(usage)
    };
    assert_eq!(cost_per_merge(window, 2, read), Some(0.00002));
    for code in [1, 2] {
        let failed = |args: &[&str]| {
            let mut value = read(args)?;
            if args[1] == "usage-batch" {
                value["results"][1]["exit_code"] = json!(code);
            }
            Some(value)
        };
        assert_eq!(cost_per_merge(window, 2, failed), None);
    }
    for bad in ["unpriced", "broken", "incomplete"] {
        let damaged = |args: &[&str]| {
            let mut value = read(args)?;
            if args[1] == "usage-batch" {
                let usage = &mut value["results"][0]["usage"];
                match bad {
                    "unpriced" => usage["breakdown"][0]["has_cost"] = json!(false),
                    "broken" => usage["breakdown"][1]["timestamp"] = json!("cut"),
                    _ => usage["refresh_incomplete"] = json!(true),
                }
            }
            Some(value)
        };
        assert_eq!(cost_per_merge(window, 2, damaged), None);
    }
}

#[test]
fn chats_present_in_only_one_window_do_not_change_the_share() {
    let first = FIRST.parse().unwrap();
    let last: chrono::NaiveDate = LAST.parse().unwrap();
    let read = |args: &[&str]| {
        Some(if args[1] == "list" {
            assert!(args
                .windows(2)
                .any(|pair| pair == ["--min-messages", "150"]));
            assert!(!args.contains(&"--include-children"));
            let extra = if args[5] == FIRST {
                "only-start"
            } else {
                "only-current"
            };
            json!({"sessions":[{"id":"fixture", "message_count":150},
                    {"id":extra,"message_count":151}]})
        } else {
            let mut usage = batch();
            if args.last() == Some(&"only-current") {
                let mut extra = usage["results"][0].clone();
                extra["requested_id"] = json!("only-current");
                extra["usage"]["breakdown"][2]["input_tokens"] = json!(10);
                usage["results"].as_array_mut().unwrap().push(extra);
            }
            usage
        })
    };
    let next = last.succ_opt().unwrap();
    let (start, cohort) = freeze((first, last), (next, next), read).unwrap();
    assert_eq!(start, 25.0);
    assert_eq!(current((next, next), &cohort, read), Some(100.0));
    assert_eq!(
        current((next, next), &cohort, |_| Some(json!({"sessions":[]}))),
        None
    );
}

#[test]
fn a_listed_chat_without_calls_in_one_window_cannot_enter_the_baseline() {
    let first = FIRST.parse().unwrap();
    let last: chrono::NaiveDate = LAST.parse().unwrap();
    let next = last.succ_opt().unwrap();
    let read = |args: &[&str]| {
        if args[1] == "list" {
            return Some(json!({"sessions":[{"id":"fixture","message_count":150},
                {"id":"second","message_count":150}]}));
        }
        let mut usage = batch();
        let mut second = usage["results"][0].clone();
        second["requested_id"] = json!("second");
        second["usage"]["breakdown"].as_array_mut().unwrap().pop();
        second["usage"]["breakdown_count"] = json!(2);
        usage["results"].as_array_mut().unwrap().push(second);
        Some(usage)
    };
    let (start, cohort) = freeze((first, last), (next, next), read).unwrap();
    assert_eq!(start, 25.0);
    assert_eq!(cohort.as_array().unwrap().len(), 1);
    let (_, both) = freeze((first, last), (first, last), read).unwrap();
    assert_eq!(current((next, next), &both, read), Some(100.0));
    let quiet = |args: &[&str]| {
        let mut answer = read(args)?;
        if args[1] == "usage-batch" {
            answer["results"][1] = json!({"requested_id":"second","exit_code":3});
        }
        Some(answer)
    };
    assert_eq!(current((first, last), &both, quiet), Some(25.0));
    let beyond = next.succ_opt().unwrap();
    let archive = Archive::load((first, last), Some((beyond, beyond)), false, |args| {
        read(args).ok_or(BAD)
    })
    .unwrap();
    assert!(archive.freeze().unwrap_err().contains("no shared chats"));
}

#[test]
fn inactive_saved_chats_do_not_erase_the_active_share() {
    // Session lists include only chats with activity during the requested dates.
    let calls = [
        ("a", "2026-01-05", 150_000, 10),
        ("b", "2026-01-05", 150_001, 10),
        ("c", "2026-01-05", 150_000, 20),
        ("a", "2026-01-06", 150_001, 30),
        ("b", "2026-01-06", 150_000, 10),
        ("other", "2026-01-07", 150_001, 100),
    ];
    let read = |args: &[&str]| {
        if args[1] == "list" {
            let ids: std::collections::BTreeSet<_> = calls
                .iter()
                .filter(|(_, day, _, _)| args[5] <= *day && *day <= args[7])
                .map(|row| row.0)
                .collect();
            let rows: Vec<_> = ids
                .into_iter()
                .map(|id| json!({"id":id,"message_count":150}))
                .collect();
            return Some(json!({"sessions":rows}));
        }
        let results: Vec<_> = args[6..].iter().map(|id| {
            let rows: Vec<_> = calls.iter().filter(|row| row.0 == *id).enumerate()
                .map(|(i, (_, day, context, cost))| quote(*cost,*context,i as u64+1,&format!("{day}T12:00:00Z")))
                .collect();
            json!({"requested_id":id,"exit_code":0,"usage":{"breakdown_count":rows.len(),"breakdown":rows}})
        }).collect();
        Some(json!({"results":results}))
    };
    let first = FIRST.parse().unwrap();
    let last: chrono::NaiveDate = LAST.parse().unwrap();
    let (start, cohort) = freeze((first, first), (first, first), read).unwrap();
    assert_eq!(start, 25.0);
    assert_eq!(cohort.as_array().unwrap().len(), 3);
    let reading = |day| {
        Archive::load((day, day), None, false, |args| read(args).ok_or(BAD))
            .unwrap()
            .current(&cohort)
            .unwrap()
    };
    let partial = reading(last);
    assert_eq!(partial.percent, Ok(75.0));
    assert_eq!(partial.not_listed, 1);
    let next = last.succ_opt().unwrap();
    let idle = reading(next);
    assert_eq!(idle.percent, Err("no saved chat was active in this period"));
    assert_eq!(idle.not_listed, 3);
}

#[test]
fn each_list_and_batch_is_read_once_and_short_failures_preserve_the_share() {
    let first = FIRST.parse().unwrap();
    let last = LAST.parse().unwrap();
    for fault in ["none", "list", "timeout", "broken", "limit"] {
        let calls = std::cell::Cell::new(0);
        let archive = Archive::load((first, last), Some((first, last)), true, |args| {
            let call = calls.get();
            calls.set(call + 1);
            if args[1] == "list" {
                assert!(args.windows(2).any(|p| p == ["--limit", "100"]));
            }
            match call {
                0 => {
                    assert!(args.windows(2).any(|p| p == ["--min-messages", "150"]));
                    Ok(json!({"sessions":[{"id":"fixture","message_count":150}]}))
                }
                1 => {
                    assert!(args.ends_with(&["--", "fixture"]));
                    Ok(batch())
                }
                2 => {
                    assert!(args.windows(2).any(|p| p == ["--max-messages", "149"]));
                    match fault {
                        "list" => Err(BAD),
                        "limit" => {
                            let rows: Vec<_> = (0..4001)
                                .map(|i| json!({"id":i.to_string(),"message_count":1}))
                                .collect();
                            Ok(json!({"sessions":rows}))
                        }
                        _ => Ok(json!({"sessions":[{"id":"short","message_count":3}]})),
                    }
                }
                3 => {
                    assert!(args.ends_with(&["--", "short"]));
                    if fault == "timeout" {
                        return Err(careerbrew_cli::steps::work_measure_chats::TIMEOUT);
                    }
                    if fault == "broken" {
                        return Ok(json!({"results":[]}));
                    }
                    let mut usage = batch();
                    usage["results"][0]["requested_id"] = json!("short");
                    Ok(usage)
                }
                _ => panic!("repeated read"),
            }
        })
        .unwrap();
        let (start, cohort) = archive.freeze().unwrap();
        assert_eq!(start, 25.0);
        let reading = archive.current(&cohort).unwrap();
        assert_eq!(reading.percent, Ok(25.0));
        assert_eq!(reading.not_listed, 0);
        if fault == "none" {
            assert_eq!(archive.cost_per_merge(2), Ok(0.00004));
        } else {
            assert!(archive.cost_per_merge(2).is_err());
        }
    }
}

#[test]
fn missing_measurements_are_reported_as_no_data() {
    strict("2026-01-10T12:00:00");
    let home = prepare_setup(&Setup {
        id: "work-measure-empty",
        cli: &[],
        files: &[],
    });
    let got = observe(
        &home,
        &["work", "measure", "--step", "0", "--json"],
        &Side::Native,
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    let report: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    for (field, value) in report.as_object().unwrap() {
        if value == "no data" {
            assert!(
                report[format!("{field}_reason")]
                    .as_str()
                    .is_some_and(|reason| !reason.is_empty()),
                "missing reason for {field}"
            );
        }
    }
    for field in [
        "inside_percent",
        "long_chat_percent",
        "lines_per_merge",
        "runner_minutes_over_start_percent",
    ] {
        assert_eq!(report[field], "no data", "{field}");
    }
    assert_eq!(report["baseline_saved"], 0);
}

#[test]
fn partial_baseline_fills_a_gap_once_without_the_plan_export() {
    strict("2026-12-30T12:00:00");
    let home = prepare_setup(&Setup {
        id: "work-measure-retry",
        cli: &[],
        files: &[],
    });
    let source = tempfile::tempdir().unwrap();
    let save = |attempt: usize| {
        let output = common::native_command(
            &home,
            &[
                "work",
                "measure",
                "--save-baseline",
                source.path().to_str().unwrap(),
                "--json",
            ],
        )
        .output()
        .unwrap();
        assert!(
            output.status.success(),
            "baseline save {attempt} returned {}",
            output.status
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    std::fs::write(source.path().join("delivered-changes.json"), "{").unwrap();
    let initial = save(1);
    assert!(initial["cost_per_merge_reason"]
        .as_str()
        .unwrap()
        .contains("delivery"));
    assert!(initial["long_chat_percent_reason"].is_string());
    assert_eq!(initial["baseline_saved"], 1);
    assert_eq!(initial["baseline"]["metrics"]["study_days"], "no data");
    assert_eq!(initial["baseline"]["metrics"]["lines_per_merge"], "no data");
    let path = source.path().join("metrics-last-sent.jsonl");
    for (attempt, minutes) in [(2, 100), (3, 300)] {
        let event = serde_json::json!({"timestamp":"2026-12-27T08:00:00Z","properties":{
            "name":"ci_runner_min_per_merge_7d","value":minutes,"readable":true}});
        std::fs::write(&path, event.to_string()).unwrap();
        let next = save(attempt);
        assert_eq!(
            next["baseline"]["metrics"]["runner_minutes_per_merge"].as_f64(),
            Some(100.0)
        );
        assert_eq!(
            next["baseline_open"].as_u64().unwrap() + 1,
            initial["baseline_open"].as_u64().unwrap()
        );
    }
}

#[test]
fn chat_text_stays_private_and_partial_input_is_not_zero() {
    strict("2026-12-30T12:00:00");
    let home = prepare_setup(&Setup {
        id: "work-measure-chat",
        cli: &[],
        files: &[],
    });
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projects/zebrafinch");
    std::fs::create_dir_all(&project).unwrap();
    let chat = project.join("main.jsonl");
    let complete = concat!(
        r#"{"type":"user","timestamp":"2026-12-29T14:00:00Z","message":{"role":"user","content":"<command-name>/work</command-name>"}}"#,
        "\n",
        r#"{"type":"assistant","timestamp":"2026-12-29T14:00:00Z","message":{"id":"a1","content":[{"type":"text","text":"zebrafinch"}],"usage":{"input_tokens":12,"cache_read_input_tokens":7,"output_tokens":1}}}"#,
        "\n"
    );
    let read = || {
        let output = common::native_command(&home, &["work", "measure", "--json"])
            .env("CLAUDE_CONFIG_DIR", dir.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        for bytes in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains("zebrafinch"));
        }
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["start_tokens"].clone()
    };
    assert_eq!(read(), "no data");
    std::fs::write(&chat, complete).unwrap();
    assert_eq!(read(), 19);
    std::fs::write(&chat, format!("{complete}{{\"type\":\"assistant\",")).unwrap();
    assert_eq!(read(), 19);
    let (start, call) = complete.split_once('\n').unwrap();
    std::fs::write(&chat, format!("{start}\n{{\"type\":\"assistant\",\n{call}")).unwrap();
    assert_eq!(read(), "no data");
}

fn fixture() -> common::Home {
    strict("2026-12-30T12:00:00");
    prepare_setup(&Setup {
        id: "work-measure-review",
        cli: &[],
        files: &[],
    })
}

#[test]
fn damaged_measurements_are_named_and_left_alone() {
    for file in ["work/measure/baseline.json", "work/measure/daily.json"] {
        let home = fixture();
        seed(&home, file, "{cut");
        let output = common::native_command(&home, &["work", "measure", "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{file}");
        let note = String::from_utf8(output.stderr).unwrap();
        assert!(
            note.contains(file)
                && note.contains("damaged")
                && note.contains("Nothing was changed")
                && note.contains("careerbrew data edit"),
            "{note}"
        );
        assert!(output.stdout.is_empty());
        let recording = if file.ends_with("baseline.json") {
            ["--save-baseline", home.home.to_str().unwrap()]
        } else {
            ["--record-start", "opened"]
        };
        let refused = common::native_command(&home, &["work", "measure"])
            .args(recording)
            .output()
            .unwrap();
        assert_eq!(refused.status.code(), Some(2));
        assert_eq!(refused.stderr, note.as_bytes());
        assert!(!home.data.join("work/measure/starts.jsonl").exists());
        assert_eq!(
            std::fs::read_to_string(home.data.join(file)).unwrap(),
            "{cut"
        );
    }
}

#[test]
fn older_and_newer_baselines_keep_saved_numbers() {
    let home = fixture();
    let file = "work/measure/baseline.json";
    seed(
        &home,
        file,
        &json!({"from":"2026-11-30","through":"2026-12-27",
        "metrics":{"study_days":4,"future_number":7}})
        .to_string(),
    );
    let report = measure(&home);
    assert_eq!(report["baseline_saved"], 1);
    assert_eq!(report["baseline"]["metrics"]["study_days"], 4);
    assert_eq!(report["baseline"]["metrics"]["start_tokens"], "no data");
    assert_eq!(report["baseline"]["metrics"]["unpriced_chats"], "no data");
    assert_eq!(
        report["baseline"]["metrics"]["unpriced_token_percent"],
        "no data"
    );
    assert!(!report.to_string().contains("future_number"));
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("delivered-changes.json"), "{").unwrap();
    let saved = common::native_command(
        &home,
        &[
            "work",
            "measure",
            "--save-baseline",
            source.path().to_str().unwrap(),
            "--json",
        ],
    )
    .output()
    .unwrap();
    assert!(saved.status.success());
    let saved: Value = serde_json::from_slice(&saved.stdout).unwrap();
    assert_eq!(saved["baseline"]["metrics"]["study_days"], 4);
    assert!(!saved.to_string().contains("future_number"));
    deploy(&home, 3);
    let compared = step_report(&home, "3", None);
    assert_eq!(
        compared["baseline"]["metrics"],
        saved["baseline"]["metrics"]
    );
    for field in ["repeat_answers", "success_red", "success_red_reason"] {
        assert!(saved["baseline"]["metrics"].get(field).is_none());
    }
    assert_eq!(compared["baseline"]["metrics"]["study_days"], 4);
}

#[test]
fn a_file_baseline_is_preserved_but_not_compared_to_viewer_cost() {
    let home = fixture();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path();
    std::fs::write(
        source.join("cost-by-session.json"),
        r#"{"fixture":{"cost":12}}"#,
    )
    .unwrap();
    let receipt = json!({"counter":"s29","from":"2026-11-30","through":"2026-12-27",
        "repos":["example/tool"],"complete":true,"merged":1,
        "changes":[{"repo":"example/tool","pr":1,"parent":"a".repeat(40),"commit":"b".repeat(40)}]});
    std::fs::write(source.join("delivered-changes.json"), receipt.to_string()).unwrap();
    let saved = common::native_command(
        &home,
        &[
            "work",
            "measure",
            "--save-baseline",
            source.to_str().unwrap(),
            "--json",
        ],
    )
    .output()
    .unwrap();
    assert!(saved.status.success());
    let result: Value = serde_json::from_slice(&saved.stdout).unwrap();
    assert_eq!(
        result["baseline"]["metrics"]["cost_per_merge"].as_f64(),
        Some(12.0)
    );
    let report = measure(&home);
    assert_eq!(report["cost_guard_red"], "no data");
    assert!(report["cost_guard_reason"]
        .as_str()
        .unwrap()
        .contains("source"));
}

#[test]
fn measurement_writes_require_web_confirmation() {
    let registry: Value = serde_json::from_str(include_str!("../registry/registry.json")).unwrap();
    let row = registry["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "work.measure")
        .unwrap();
    assert!(row["confirm"].as_str().is_some_and(|s| !s.is_empty()));
}

fn seed(home: &common::Home, file: &str, text: &str) {
    let path = home.data.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn measure(home: &common::Home) -> Value {
    let output = common::native_command(home, &["work", "measure", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cut_tail_preserves_token_rows_and_medians() {
    let home = fixture();
    let project = home.home.join(".claude/projects/example");
    std::fs::create_dir_all(&project).unwrap();
    let chat = project.join("work.jsonl");
    let mut rows = String::new();
    for day in ["2026-12-27", "2026-12-29"] {
        let timestamp = format!("{day}T12:00:00Z");
        rows += &format!(
            "{}\n{}\n",
            json!({"type":"user","timestamp":timestamp,"message":{"content":"<command-name>/work</command-name>"}}),
            json!({"type":"assistant","timestamp":timestamp,"message":{"id":day,"usage":{"input_tokens":12,"output_tokens":1}}})
        );
    }
    rows.push_str("{\"type\":\"assistant\",");
    std::fs::write(chat, rows).unwrap();
    std::fs::write(project.join("unrelated.jsonl"), "{\"type\":\"assistant\",").unwrap();
    let run = |json: bool| {
        let mut cmd =
            common::native_command(&home, &["work", "tokens", "--change-day", "2026-12-28"]);
        if json {
            cmd.arg("--json");
        }
        let output = cmd.output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let text = run(false);
    assert!(text.contains("2026-12-27: 13 new tokens"), "{text}");
    assert!(text.contains("median new tokens a /work day: 13"));
    assert!(text.contains("median 13 before (1 day(s)), 13 after"));
    assert!(text.contains("1 chat or folder could not be read completely"));
    let report: Value = serde_json::from_str(&run(true)).unwrap();
    assert_eq!(report["incomplete_chats"], 1);
    assert_eq!(report["median_new_tokens"], 13);
}

#[test]
fn a_cut_between_work_days_can_hide_the_next_first_call() {
    let home = fixture();
    let project = home.home.join(".claude/projects/example");
    std::fs::create_dir_all(&project).unwrap();
    let path = project.join("work.jsonl");
    let day = |date: &str| {
        let at = format!("{date}T12:00:00Z");
        format!(
            "{}\n{}\n",
            json!({"type":"user","timestamp":at,"message":{"content":"<command-name>/work</command-name>"}}),
            json!({"type":"assistant","timestamp":at,"message":{"id":date,"usage":{"input_tokens":9}}})
        )
    };
    std::fs::write(
        path,
        format!(
            "{}{{\"type\":\"assistant\",\n{}",
            day("2026-12-28"),
            day("2026-12-29")
        ),
    )
    .unwrap();
    assert_eq!(measure(&home)["start_tokens"], "no data");
}

#[test]
fn delivered_changes_follow_settings_and_require_matching_origins() {
    let home = fixture();
    let app = tempfile::tempdir().unwrap();
    let tool = tempfile::Builder::new()
        .prefix("tool")
        .tempdir_in(&home.home)
        .unwrap();
    for (root, name) in [(app.path(), "example/app"), (tool.path(), "example/tool")] {
        git(root, &["init", "-q", "-b", "main"]);
        git(
            root,
            &[
                "remote",
                "add",
                "origin",
                &format!("git@github.com:{name}.git"),
            ],
        );
    }
    git(tool.path(), &["commit", "-qm", "base", "--allow-empty"]);
    std::fs::write(tool.path().join("example.rs"), "one\ntwo\nthree\n").unwrap();
    git(tool.path(), &["add", "example.rs"]);
    git(tool.path(), &["commit", "-qm", "change"]);
    let receipt = app.path().join("receipt.json");
    let row = json!({"repo":"example/tool","pr":9,"parent":git(tool.path(),&["rev-parse","HEAD^"]),
        "commit":git(tool.path(),&["rev-parse","HEAD"])});
    std::fs::write(
        &receipt,
        json!({"counter":"s29","from":"2026-12-23","through":"2026-12-29",
        "repos":["example/tool"],"complete":true,"merged":1,"changes":[row]})
        .to_string(),
    )
    .unwrap();
    let read = || {
        let output = common::native_command(&home, &["work", "measure", "--json"])
            // Locally it can still be Dec 29. The seven complete UTC dates end on Dec 29.
            .env("CAREERBREW_NOW", "2026-12-29T20:00:00-05:00")
            .env("CAREERBREW_NATIVE_REPO", app.path())
            .env("REVAMP_DELIVERED_CHANGES", &receipt)
            .env(
                "CAREERBREW_MEASURE_CHECKOUTS",
                json!({"example/tool":tool.path()}).to_string(),
            )
            .output()
            .unwrap();
        assert!(output.status.success());
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(!value.to_string().contains("example/"));
        value
    };
    seed(
        &home,
        "work/measure/baseline.json",
        &json!({
            "from":"2026-11-30","through":"2026-12-27","cost_source":"file",
            "metrics":{"lines_per_merge":4,"cost_per_merge":12}
        })
        .to_string(),
    );
    let reading = read();
    assert_eq!(reading["cost_guard_red"], 1);
    assert_eq!(reading["lines_per_merge"].as_f64(), Some(3.0));
    assert!(reading["cost_per_merge_reason"]
        .as_str()
        .unwrap()
        .contains("program missing"));
    seed(&home, "settings.yaml", "indie_roots: '~'\n");
    let discovered = common::native_command(&home, &["work", "measure", "--json"])
        .env("CAREERBREW_NOW", "2026-12-29T20:00:00-05:00")
        .env("CAREERBREW_NATIVE_REPO", app.path())
        .env("REVAMP_DELIVERED_CHANGES", &receipt)
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&discovered.stdout).unwrap();
    assert_eq!(report["lines_per_merge"].as_f64(), Some(3.0));
    let original = std::fs::read(&receipt).unwrap();
    std::fs::write(
        &receipt,
        json!({"counter":"s29","from":"2026-12-23","through":"2026-12-29",
        "repos":["example/tool"],"complete":true,"merged":0,"changes":[]})
        .to_string(),
    )
    .unwrap();
    assert!(read()["cost_per_merge_reason"]
        .as_str()
        .unwrap()
        .contains("no deliveries in the last seven days"));
    std::fs::write(&receipt, original).unwrap();
    git(tool.path(), &["remote", "remove", "origin"]);
    let missing = read();
    assert_eq!(missing["lines_per_merge"], "no data");
    assert!(missing["lines_per_merge_reason"]
        .as_str()
        .unwrap()
        .contains("origin"));
    git(app.path(), &["remote", "remove", "origin"]);
    let missing = read();
    for key in ["waiting_changes", "main_red"] {
        assert_eq!(missing[key], "no data");
        assert!(missing[format!("{key}_reason")]
            .as_str()
            .unwrap()
            .contains("origin"));
    }
}

#[test]
fn unreadable_chat_folder_is_counted() {
    let home = fixture();
    std::fs::create_dir_all(home.home.join(".claude")).unwrap();
    std::fs::write(home.home.join(".claude/projects"), "not a directory").unwrap();
    let output = common::native_command(&home, &["work", "tokens", "--json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["incomplete_chats"], 1);
}

#[test]
fn only_missing_sessions_inside_the_window_withhold_a_start() {
    let home = fixture();
    let project = home.home.join(".claude/projects/example");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("work.jsonl"),concat!(
        r#"{"type":"user","timestamp":"2026-12-29T14:00:00Z","message":{"content":"<command-name>/work</command-name>"}}"#,"\n",
        r#"{"type":"assistant","timestamp":"2026-12-29T14:01:00Z","message":{"id":"a","usage":{"input_tokens":12}}}"#,"\n"
    )).unwrap();
    for (day, expected) in [("2026-12-01", json!(12)), ("2026-12-29", json!("no data"))] {
        seed(&home,"work/sessions.json",&json!({"sessions":[{"id":"absent","project":"sample","day":day,"started":format!("{day}T12:00:00Z"),"ended":""}]}).to_string());
        assert_eq!(measure(&home)["start_tokens"], expected);
    }
    let sessions: Vec<_> = (0..10).map(|i| {
        let id = format!("project-{i}");
        if i != 0 {
            std::fs::write(project.join(format!("{id}.jsonl")), concat!(
                r#"{"type":"assistant","timestamp":"2026-12-29T14:01:00Z","message":{"id":"call","usage":{"input_tokens":42}}}"#,"\n"
            )).unwrap();
        }
        json!({"id":id,"project":"sample","day":"2026-12-29","started":"2026-12-29T12:00:00Z","ended":""})
    }).collect();
    seed(
        &home,
        "work/sessions.json",
        &json!({"sessions":sessions}).to_string(),
    );
    let report = measure(&home);
    assert_eq!(report["start_tokens"], 12);
    assert_eq!(report["start_tokens_missing_chats"], 1);
    std::fs::remove_file(project.join("project-1.jsonl")).unwrap();
    let report = measure(&home);
    assert_eq!(report["start_tokens"], "no data");
    assert_eq!(report["start_tokens_missing_chats"], 2);
    assert!(report["start_tokens_reason"]
        .as_str()
        .unwrap()
        .contains("10%"));
}

#[path = "common/day_home.rs"]
mod day_home;

fn brief_home() -> common::Home {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "work-brief",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    day_home::day_tools(&mut home);
    common::fake_tools(
        &mut home,
        &[(
            "gh",
            r#"test "$*" = "issue list --repo sample/project --state open --label roadmap --limit 100 --json number,labels,assignees" || exit 1
echo '[{"number":42,"labels":[],"assignees":[]}]'"#,
        )],
    );
    home
}

fn brief(home: &common::Home, words: &str, legacy: bool) -> String {
    let out = common::native_command(home, &["work", "brief"])
        .env("CAREERBREW_WORK_PLAN", "sample/project:roadmap")
        .env("CAREERBREW_WORK_ARGS", words)
        .env("CAREERBREW_WORK_LEGACY", if legacy { "1" } else { "0" })
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.chars().count() <= 4000);
    text
}

#[test]
fn an_extra_command_is_counted() {
    use std::fs;
    let home = fixture();
    let repo = home.home.join("copy");
    for dir in ["commands", "skills/sample", "web/src"] {
        fs::create_dir_all(repo.join(dir)).unwrap();
    }
    for file in [
        "Cargo.toml",
        "Agentfile.yaml",
        "commands/work.md",
        "web/src/router.ts",
    ] {
        fs::copy(common::repo().join(file), repo.join(file)).unwrap();
    }
    fs::write(repo.join("skills/sample/SKILL.md"), "Sample").unwrap();
    fs::write(repo.join("commands/extra.md"), "Extra").unwrap();
    let output = common::native_command(&home, &["work", "measure", "--step", "2", "--json"])
        .env("CAREERBREW_NATIVE_REPO", repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["surface"]["commands"], 2);
}

#[test]
fn work_parts_are_explicit_on_both_roles() {
    let home = brief_home();
    // Keep the host's live preflight warnings out of the byte comparison.
    seed(
        &home,
        "day/work-2026-11-20.json",
        r#"{"day":"2026-11-20","start":{"preflight":[{"check":"synthetic","ok":true}]}}"#,
    );
    let plain = common::native_command(&home, &["work", "brief"])
        .env("CAREERBREW_WORK_PLAN", "")
        .output()
        .unwrap();
    assert!(plain.status.success());
    // Plain personal brief on main before the command moves.
    assert_eq!(
        careerbrew_policy::canary::sha256_hex(&String::from_utf8(plain.stdout).unwrap()),
        "8eb64327404f217e6878c4eb82c4fcf6f4ce119fe27f8906d664fa3e18b3aa95"
    );
    for role in ["personal", "corporate"] {
        seed(&home, "machine.yaml", &format!("role: {role}\n"));
        for words in ["", "app", "checkup full", "grind", "careerbrew"] {
            let result = common::native_command(&home, &["day", "run", "--json"])
                .env("CAREERBREW_WORK_ARGS", words)
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            let plan: Value = serde_json::from_slice(&result.stdout).unwrap();
            let mode = &plan["mode"];
            let tracks = mode["tracks"].as_array().unwrap();
            if words == "careerbrew" {
                assert!(tracks.is_empty());
                assert!(mode["refused"]
                    .as_str()
                    .unwrap()
                    .ends_with(", app, checkup, grind"));
            } else if words.is_empty() {
                for id in ["app", "checkup", "grind"] {
                    assert!(!tracks.iter().any(|t| t["id"] == id));
                    assert!(mode["skipped"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|t| t["track"] == id));
                }
            } else {
                let id = words.split_whitespace().next().unwrap();
                assert_eq!(mode["argument"], words);
                assert_eq!(tracks.len(), 1);
                assert_eq!(tracks[0]["id"], id);
                let path = format!("skills/careerbrew-work-day/parts/{id}.md");
                assert_eq!(
                    tracks[0]["skills"],
                    json!([format!("$(careerbrew where)/{path}")])
                );
                assert!(brief(&home, words, false).contains(&path));
            }
        }
    }
}

#[test]
fn work_brief_tracks_and_rollback() {
    let home = brief_home();
    let plain = brief(&home, "", false);
    assert!(plain.contains("Continue open issue #42"));
    assert!(plain.contains("indie: careerbrew indie run --json"));
    let named = brief(&home, "plan second roadmap", false);
    assert!(named.contains("plan:") && named.contains("careerbrew-work-plan"));
    assert!(!named.contains("Continue open issue") && !named.contains("indie:"));
    assert!(!brief(&home, "review", false).contains("Continue open issue"));
    let refusal = brief(&home, "unknown", false);
    assert!(refusal
        .contains("I do not know `unknown`; tracks: work-day, job-switch, indie, learn, plan"));
    assert!(refusal.contains("start nothing"));
    assert_eq!(
        brief(&home, "", true),
        "Legacy: read tracks.md and run careerbrew day run --json.\n"
    );
    let old = common::native_command(&home, &["day", "run", "--json"])
        .env("CAREERBREW_WORK_LEGACY", "1")
        .env("CAREERBREW_WORK_ARGS", "")
        .output()
        .unwrap();
    assert!(old.status.success());
    let plan: Value = serde_json::from_slice(&old.stdout).unwrap();
    assert_eq!(plan["mode"]["tracks"][0]["id"], "indie");
    assert_eq!(plan["mode"]["tracks"].as_array().unwrap().len(), 1);
    let mut home = home;
    common::fake_tools(&mut home, &[("gh", "echo '[]'")]);
    assert!(!brief(&home, "", false).contains("plan:"));
    common::fake_tools(&mut home, &[("gh", "exit 1")]);
    assert!(brief(&home, "", false).contains("Plan lookup unavailable"));
    seed(&home, "machine.yaml", "role: corporate\n");
    let refused = brief(&home, "plan", false);
    assert!(refused.contains("personal-only"));
    assert!(!refused.contains("Continue open issue") && !refused.contains("plan:"));
    let corporate = brief(&home, "", false);
    assert!(corporate.contains("corporate-setup: careerbrew machine ready"));
    assert!(corporate.contains("work-day: careerbrew day start"));
    assert!(!corporate.contains("Continue open issue"));
}

#[test]
fn work_brief_large_home_keeps_rules_whole() {
    let home = brief_home();
    seed(&home, "jobs/search.json", r#"{"started":"2026-10-01"}"#);
    // Fill one source to the planner's limit. Use large descriptions so the
    // input is bigger than the six files the old start read.
    let about = "syntheticword".repeat(240);
    let steps = (0..careerbrew_workday::steps::MAX_STEPS)
        .map(|i| format!("- step: /synthetic-{i:052}\n  about: {about}\n"))
        .collect::<String>();
    assert!(steps.len() > 88_356);
    seed(
        &home,
        "settings.yaml",
        &format!("timezone: Etc/UTC\nwork_steps:\n{steps}"),
    );
    seed(
        &home,
        "day/work-2026-11-20.json",
        r#"{"day":"2026-11-20","questions":[{"id":"q1","step":"/one","text":"Which choice?"}]}"#,
    );
    seed(&home, "out/day-gate/fixes-2026-11-20.md", "- retry\n");
    let (text, _) = start_with_rule(&home);
    assert!(
        text.contains("Questions (1): q1") && text.contains("Fixes (1):"),
        "{text}"
    );
    assert!(text.contains("$(careerbrew where)"));
    assert!(text.find("job-switch:").unwrap() < text.find("Continue open issue").unwrap());
    assert!(text.find("job-switch:").unwrap() < text.find("indie:").unwrap());
    assert!(text.contains("Never apply or message anyone."));
    assert!(
        text.contains("Details omitted. 1 line dropped.")
            && text.contains("careerbrew day run --json")
    );
    assert!(!text.contains("syntheticword"));
    assert!(!text.contains("step 30 stage"));
    let text = brief(&home, &format!("learn {}", "界".repeat(16000)), false);
    assert!(text.contains("learn: careerbrew learn list"));
    assert!(!text.contains('界'));
}

#[test]
fn work_brief_overflow_keeps_only_complete_rules_after_redaction() {
    use careerbrew_cli::steps::work_brief::bounded;
    let exact = "界".repeat(3999);
    assert_eq!(bounded(&exact, &[]), format!("{exact}\n"));
    let first = "Never send a draft.";
    let oversized = format!("{first}\nStart {} end\nAnother line", "界".repeat(4000));
    let text = bounded(&oversized, &[]);
    assert!(text.starts_with(&format!("{first}\nDetails omitted. 2 lines dropped.")));
    assert!(text.contains("careerbrew day run --json"));
    assert!(!text.contains("Start") && text.chars().count() <= 4000);
    // The term crosses the boundary. Hiding it first makes the whole line fit.
    let term = "syntheticcanary".repeat(8);
    let input = format!("{} {term} end", "x".repeat(3950));
    let text = bounded(&input, &[term]);
    assert!(!text.contains("syntheticcanary"));
    assert!(text.ends_with(" end\n") && text.chars().count() <= 4000);
}

fn same_day_error(home: &common::Home, needle: &str) -> i32 {
    let invoke = |args: &[&str]| common::native_command(home, args).output().unwrap();
    let day = invoke(&["day", "run", "--json"]);
    let short = invoke(&["work", "brief"]);
    assert!(!day.status.success(), "{day:?}");
    assert!(
        format!(
            "{}{}",
            String::from_utf8_lossy(&day.stdout),
            String::from_utf8_lossy(&day.stderr)
        )
        .contains(needle),
        "{day:?}"
    );
    assert_eq!(short.status.code(), day.status.code());
    assert_eq!(short.stdout, day.stdout);
    assert_eq!(short.stderr, day.stderr);
    short.status.code().unwrap()
}

#[test]
fn brief_keeps_day_failures() {
    let home = brief_home();
    seed(&home, "settings.yaml", "work_steps: invalid\n");
    same_day_error(&home, "work_steps");
    seed(&home, "settings.yaml", "timezone: Etc/UTC\n");
    seed(
        &home,
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
    );
    seed(
        &home,
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: '1'\nwork_steps:\n  - step: /a\n    after:\n",
    );
    same_day_error(&home, "invalid manifest");
}

#[test]
fn brief_keeps_write_failure() {
    use std::os::unix::fs::PermissionsExt;
    let home = brief_home();
    seed(&home, "settings.yaml", "work_steps: [/one]\n");
    let folder = home.data.join("day");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    assert_eq!(same_day_error(&home, "cannot write to its data folder"), 2);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn brief_prepares_day_settings_except_for_rollback() {
    let home = brief_home();
    seed(&home, "settings.yaml", "work_end: impossible\n");
    same_day_error(&home, "work_end");
    seed(&home, "plugins.lock.json", "{");
    assert!(brief(&home, "", true).starts_with("Legacy:"));
}

#[test]
fn brief_names_damaged_input() {
    let home = brief_home();
    assert_damaged_file(&home, "jobs/search.json", "{");
    let yaml = brief_home();
    assert_damaged_file(&yaml, "settings.yaml", "work_steps: [");
}

fn assert_damaged_file(home: &common::Home, file: &str, broken: &str) {
    seed(home, file, broken);
    let out = common::native_command(home, &["work", "brief"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains(&format!("careerbrew data edit {file}")),
        "{text}"
    );
    assert!(!text.contains("unsupported"));
}

#[test]
fn brief_lists_all_nonempty_groups() {
    let plan = json!({
        "question_records":[{"id":"q1"},{"id":"q2"}],
        "pm_promises":{"items":[{"due":"2026-11-20"}]},
        "chat_promises":{"items":[{"due":"2026-11-19"}]},
        "skipped":[{"step":"/skip","why":"off"}],
        "dashboard":{"rows":[{"step":"/wait","status":"blocked","needs_you":true},{"step":"/broken","status":"failed"}]}
    });
    let lines = careerbrew_cli::steps::work_brief::alerts(
        &plan,
        Some("- checkout canary: dirty\n- retry\n"),
    );
    assert!(!lines.join("\n").contains("canary"));
    for first in [
        "Questions (2): q1",
        "PM promises (1): 2026-11-20",
        "Chat promises (1): 2026-11-19",
        "Skipped (1): /skip",
        "Attention (1): /wait",
        "Blocked (1): /wait",
        "Failed (1): /broken",
        "Fixes (2): checkout needs attention",
    ] {
        assert!(
            lines
                .iter()
                .any(|s| s.contains(first) && s.contains("careerbrew day run --json")),
            "{first}: {lines:?}"
        );
    }
}

#[test]
fn brief_next_step_follows_live_status() {
    let home = brief_home();
    seed(&home, "settings.yaml", "work_steps: [/one, /two]\n");
    seed(
        &home,
        "day/work-2026-11-20.json",
        r#"{"day":"2026-11-20","rows":[{"step":"/one","status":"done"},{"step":"/two","status":"running"}]}"#,
    );
    let text = brief(&home, "work", false);
    assert!(text.contains("Next /two (running)"), "{text}");
}

#[test]
fn brief_suggests_only_a_ready_plan_issue() {
    const FAILED: &str = "Plan lookup unavailable.";
    let taken = r#"{"number":9,"labels":[{"name":"blocked"}],"assignees":[]},
        {"number":8,"labels":[],"assignees":[{"login":"example"}]}"#;
    let ready = r#"{"number":7,"labels":[{"name":"tasks.md"}],"assignees":[]},
        {"number":6,"labels":[],"assignees":[]}"#;
    let full = vec![r#"{"number":8,"labels":[{"name":"blocked"}],"assignees":[]}"#; 100].join(",");
    for (answer, expected) in [
        (format!("echo '[{taken},{ready}]'"), Some("open issue #7 ")),
        (format!("echo '[{taken}]'"), Some("Check current workers")),
        ("echo '[]'".into(), None),
        (format!("echo '[{full}]'"), Some("Plan lookup incomplete")),
        (r#"echo '[{"number":5}]'"#.into(), Some(FAILED)),
        (
            r#"echo '[{"number":4,"labels":[{}],"assignees":[]}]'"#.into(),
            Some(FAILED),
        ),
        ("echo canary".into(), Some(FAILED)),
        ("exit 1".into(), Some(FAILED)),
        ("exec sleep 30".into(), Some(FAILED)),
    ] {
        let mut home = brief_home();
        let answer = format!(
            r#"[ "$*" = "issue list --repo sample/project --state open --label roadmap --limit 100 --json number,labels,assignees" ] || exit 1
{answer}"#
        );
        common::fake_tools(&mut home, &[("gh", &answer)]);
        let text = brief(&home, "", false);
        match expected {
            Some(part) => assert!(text.contains(part), "{answer}: {text}"),
            None => assert!(
                !text.contains("open issue #") && !text.contains(FAILED),
                "{answer}: {text}"
            ),
        }
    }
}

#[test]
fn brief_unconfigured_never_probes_gh() {
    let mut home = brief_home();
    common::fake_tools(
        &mut home,
        &[("gh", ": > \"$CAREERBREW_HOME/probed\"; exit 1")],
    );
    let out = common::native_command(&home, &["work", "brief"])
        .env_remove("CAREERBREW_WORK_PLAN")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("CAREERBREW_WORK_PLAN=") && !text.contains("lookup unavailable"));
    assert!(!home.data.join("probed").exists());
}

#[test]
fn brief_and_full_start_share_routing_rules() {
    let command = include_str!("../../../commands/work.md");
    let shared = command.split_once("## Both starts").unwrap().1;
    for phrase in [
        "never pick tracks yourself",
        "mode.skipped",
        "done_when",
        r#"The words in `mode.pass_through` ("end of day", "review") go to each track that runs."#,
    ] {
        assert!(shared.contains(phrase));
    }
    let home = brief_home();
    for words in ["end of day", "review", "plan Roadmap  Part Two"] {
        let day = common::native_command(&home, &["day", "run", "--json"])
            .env("CAREERBREW_WORK_ARGS", words)
            .output()
            .unwrap();
        assert!(day.status.success(), "{day:?}");
        let plan: Value = serde_json::from_slice(&day.stdout).unwrap();
        assert_eq!(plan["mode"]["argument"], words);
        let text = brief(&home, words, false);
        for track in plan["mode"]["tracks"].as_array().unwrap() {
            assert!(
                text.lines()
                    .any(|l| l.starts_with(&format!("{}:", track["id"].as_str().unwrap()))),
                "{text}"
            );
        }
    }
    assert!(brief(&home, "indie", false).contains("careerbrew indie end"));
    assert!(brief(&home, "study", false).contains("taught and graded"));
}

#[test]
fn brief_fixes_command_works_through_a_pipe() {
    let home = brief_home();
    seed(
        &home,
        "out/day-gate/fixes-2026-11-20.md",
        "- sync: failed\n",
    );
    let text = brief(&home, "", false);
    assert!(!text.contains("careerbrew data show out/"));
    let command = text
        .lines()
        .find(|line| line.starts_with("Fixes (1):"))
        .unwrap()
        .split_once(" — careerbrew ")
        .unwrap()
        .1;
    let args = command.split_whitespace().collect::<Vec<_>>();
    let out = common::native_command(&home, &args)
        .stdout(std::process::Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let plan: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(plan["fixes"]
        .as_str()
        .unwrap()
        .ends_with("fixes-2026-11-20.md"));
}

const DAY_READ: &str = "Read careerbrew day run --json once with the same arguments before the first step. Its text fields are your instructions.";

fn start_with_rule(home: &common::Home) -> (String, Value) {
    let out = common::native_command(home, &["day", "run", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let plan: Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = brief(home, "", false);
    assert_eq!(text.lines().next(), plan["rule"].as_str());
    (text, plan)
}

#[test]
fn corporate_brief_requires_the_full_work_day_instructions() {
    let home = brief_home();
    seed(&home, "machine.yaml", "role: corporate\n");
    let (text, _) = start_with_rule(&home);
    assert!(
        text.lines()
            .any(|line| line.starts_with("work-day:") && line.contains(DAY_READ)),
        "{text}"
    );
}

#[test]
fn personal_brief_keeps_the_rule_without_a_second_plan_read() {
    let home = brief_home();
    let (text, plan) = start_with_rule(&home);
    assert!(!text.contains(DAY_READ));
    assert!(text.contains(plan["growth"]["suggest"].as_str().unwrap()));
}

#[test]
fn brief_counts_failed_checks_and_source_errors_without_their_text() {
    use careerbrew_cli::steps::work_brief::alerts;
    let plan = json!({
        "start_of_day":{"preflight":[{"ok":false},{"ok":true,"status":"warn"},{"ok":false}]},
        "steps":[{"source_error":"syntheticcanary"},{"source_error":""},{}]
    });
    assert_eq!(
        alerts(&plan, None),
        ["Failed start checks: 2. Steps with source errors: 1. See careerbrew day run --json."]
    );
    assert!(alerts(&json!({"start_of_day":{"preflight":[{"ok":true}]}}), None).is_empty());
}

// US-3163. Only the native registry has work.rank.
fn rank(home: &common::Home, input: Value, limit: &str, pipe: bool) -> Value {
    let path = home.home.join("tasks.json");
    std::fs::write(&path, input.to_string()).unwrap();
    let mut cmd = common::native_command(home, &["work", "rank", "--limit", limit, "--json"]);
    if pipe {
        cmd.stdin(std::fs::File::open(path).unwrap());
    } else {
        cmd.arg("--tasks").arg(path);
    }
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text.lines().count(),
        1,
        "--json gives one compact decision report"
    );
    assert!(!text.contains("canary"));
    serde_json::from_str(&text).unwrap()
}

fn ranked_home() -> common::Home {
    let home = fixture();
    seed(
        &home,
        "settings.yaml",
        "project_priority: [alpha, beta, gamma, delta]\n",
    );
    seed(&home, "work/ranking.yaml", "projects:\n  alpha: {kind: goal, goal: canary}\n  beta: {kind: goal, goal: canary}\n  gamma: {kind: upkeep}\n");
    home
}

fn numbers(report: &Value) -> Vec<u64> {
    report["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            assert!(!t["reason"].as_str().unwrap().is_empty());
            t["number"].as_u64().unwrap()
        })
        .collect()
}

#[test]
fn urgent_and_four_to_one_keep_project_order_and_skip_taken_work() {
    let home = ranked_home();
    let data = json!([
        {"project":"beta","tasks":[{"number":9,"goal_link":"canary"},{"number":10,"urgent":true}]},
        {"project":"alpha","tasks":[
            {"number":1,"assigned":true,"urgent":true},{"number":2,"blocked":true},
            {"number":3,"open_pr":true},{"number":4},{"number":5,"goal_link":"canary"},
            {"number":6,"goal_link":"canary"},{"number":7,"goal_link":"canary"},
            {"number":8,"goal_link":"canary"},{"number":8,"goal_link":"canary"}]},
        {"project":"gamma","tasks":[{"number":11,"goal_link":"canary"}]}
    ]);
    let report = rank(&home, data.clone(), "7", true);
    assert_eq!(numbers(&report), [10, 5, 6, 7, 8, 4, 9]);
    assert_eq!(report["tasks"][5]["kind"], "upkeep");
    seed(&home, "work/ranking.yaml", "enabled: false\n");
    assert_eq!(numbers(&rank(&home, data, "4", false)), [9, 10, 4, 5]);
}

#[test]
fn removing_a_project_overrides_saved_goals_and_emergencies() {
    let home = ranked_home();
    let data = json!([
        {"project":"alpha","tasks":[{"number":1,"urgent":true},{"number":2,"goal_link":"canary"}]},
        {"project":"beta","error":"canary"},
        {"project":"delta","tasks":"canary"},
        {"project":"gamma","tasks":[{"number":3,"goal_link":"canary"},{"number":4},{"number":5,"security":true},{"number":6,"broken_main":true}]}
    ]);
    assert_eq!(
        numbers(&rank(&home, data.clone(), "5", false)),
        [1, 5, 6, 2, 3]
    );
    seed(
        &home,
        "settings.yaml",
        "project_priority: [beta, gamma, delta]\n",
    );
    let report = rank(&home, data.clone(), "5", false);
    assert_eq!(numbers(&report), [5, 6, 3]);
    assert_eq!(report["tasks"][2]["kind"], "upkeep");
    assert_eq!(report["failed_projects"], json!(["beta", "delta"]));
    let notice = report["notice"].as_str().unwrap();
    assert!(
        notice.contains("beta") && notice.contains("read it again"),
        "{notice}"
    );
    assert!(!notice.contains("Goal queue empty"));
    seed(&home, "work/ranking.yaml", "enabled: false\n");
    assert_eq!(numbers(&rank(&home, data, "5", true)), [3, 4, 5, 6]);
}

#[test]
fn disabled_ranking_still_explains_when_all_reads_fail() {
    let home = ranked_home();
    seed(&home, "work/ranking.yaml", "enabled: false\n");
    let batches =
        ["alpha", "beta", "gamma", "delta"].map(|project| json!({"project":project,"error":true}));
    let report = rank(&home, json!(batches), "5", true);
    assert!(numbers(&report).is_empty());
    assert_eq!(report["notice"], "Check warnings before retrying the plan.");
}

#[test]
fn duplicate_rows_cannot_override_a_block_and_upkeep_has_a_ceiling() {
    let home = ranked_home();
    let data = json!([{"project":"alpha","tasks":[
        {"number":1,"urgent":true},{"number":1,"blocked":true},
        {"number":2,"assignees":["owner"]},{"number":3,"state":"closed"},
        {"number":4,"goal_link":"  "},{"number":5},{"number":6}]}]);
    assert_eq!(numbers(&rank(&home, data.clone(), "6", true)), [4]);
    assert_eq!(numbers(&rank(&home, data, "10", false)), [4]);
    let goals: Vec<_> = (1..=6)
        .map(|number| json!({"number":number,"goal_link":"canary"}))
        .collect();
    assert_eq!(
        numbers(&rank(
            &home,
            json!([{"project":"alpha","tasks":goals}]),
            "5",
            false
        )),
        [1, 2, 3, 4, 5]
    );
}

#[test]
fn unreadable_snapshot_is_an_error_without_a_payload() {
    let home = ranked_home();
    seed(&home, "broken.json", "canary");
    let path = home.data.join("broken.json");
    let output =
        common::native_command(&home, &["work", "rank", "--tasks", path.to_str().unwrap()])
            .output()
            .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.starts_with("work rank:") && message.contains("broken.json"));
    assert!(!message.contains("canary"));
}

// #3163 intentional difference: the first edit offers a commented example.
#[test]
fn first_ranking_edit_can_cancel_or_save_an_example() {
    let mut home = fixture();
    seed(&home, "settings.yaml", "project_priority: [alpha]\n");
    let editor = home._dir.path().join("edit.sh");
    common::with_env(
        &mut home,
        "EDITOR",
        &format!("/bin/sh '{}'", editor.display()),
    );
    let file = "work/ranking.yaml";
    let args = ["data", "edit", file];
    std::fs::write(
        &editor,
        "grep -q '^# projects:' \"$1\" && grep -q 'kind: goal' \"$1\" || exit 1\n",
    )
    .unwrap();
    let cancel = common::terminal_current(&home, &args);
    assert_eq!(cancel.code, Some(0), "{cancel:?}");
    assert!(!home.data.join(file).exists());
    std::fs::write(
        &editor,
        "printf 'projects:\\n  alpha: {kind: goal, goal: canary}\\n' >> \"$1\"\n",
    )
    .unwrap();
    let save = common::terminal_current(&home, &args);
    assert_eq!(save.code, Some(0), "{save:?}");
    assert!(home.data.join(file).is_file());
    let report = rank(
        &home,
        json!([{"project":"alpha","tasks":[{"number":1,"goal_link":"example"}]}]),
        "5",
        true,
    );
    assert_eq!(report["tasks"][0]["kind"], "goal");
}

#[test]
fn invalid_settings_explain_caller_order_but_empty_membership_still_excludes_everything() {
    let input = json!([
        {"project":"beta","tasks":[{"number":2},{"number":3,"assigned":true}]},
        {"project":"alpha","tasks":[{"number":1,"urgent":true}]}]);
    for (file, text, key) in [
        ("settings.yaml", "{}", "project_priority"),
        ("settings.yaml", "project_priority: 42", "project_priority"),
        ("settings.yaml", "[wrong]", "project_priority"),
        ("work/ranking.yaml", "projects: [alpha]", "projects"),
        (
            "work/ranking.yaml",
            "projects: {alpha: {kind: Goal}}",
            "kind",
        ),
        ("work/ranking.yaml", "enabled: maybe", "enabled"),
    ] {
        let home = ranked_home();
        seed(&home, file, text);
        let report = rank(&home, input.clone(), "5", false);
        assert_eq!(numbers(&report), [2, 1], "{file} {key}");
        let notice = report["notice"].as_str().unwrap();
        for term in [file, key, "caller order"] {
            assert!(notice.contains(term), "{notice}");
        }
        assert!(!notice.contains("empty"));
        assert!(!notice.contains("could not be read"));
        seed(&home, "settings.yaml", "project_priority: []\n");
        assert!(numbers(&rank(&home, input.clone(), "5", true)).is_empty());
    }
}

#[test]
fn item_diagnostics_and_stronger_duplicates_keep_other_work() {
    let home = ranked_home();
    let input = json!([
        {"tasks":[]},
        {"project":"Alpha","tasks":[{"number":7}]},
        {"project":"alpha","error":false,"tasks":[
            {"number":1,"goal_link":"example"},{"number":2},{"number":"canary"},
            {"number":3,"urgent":"true"},{"number":2,"urgent":true,"goal_link":"canary"},
            {"number":4},{"number":4,"goal_link":"example"}]}]);
    let report = rank(&home, input, "5", true);
    assert_eq!(numbers(&report), [2, 3, 1, 4]);
    assert_eq!(report["tasks"][0]["kind"], "goal");
    assert_eq!(report["tasks"][3]["kind"], "goal");
    assert_eq!(report["failed_projects"], json!([]));
    let warnings = report["warnings"].to_string();
    for term in ["batch 1", "Alpha", "alpha", "task 3", "number", "urgent"] {
        assert!(warnings.contains(term), "{warnings}");
    }
}

#[test]
fn rank_rejects_zero_and_explains_where_to_supply_input() {
    let home = ranked_home();
    for (args, key) in [
        (vec!["work", "rank", "--limit", "0"], "--limit"),
        (vec!["work", "rank"], "--tasks"),
        (
            vec!["work", "rank", "--tasks", "missing.json"],
            "missing.json",
        ),
    ] {
        let result = common::terminal_current(&home, &args);
        assert_eq!(result.code, Some(2), "{result:?}");
        assert!(
            result.stdout.contains("work rank:") && result.stdout.contains(key),
            "{result:?}"
        );
    }
}

#[test]
fn empty_priority_explains_all_exclusions_once() {
    let home = ranked_home();
    seed(&home, "settings.yaml", "project_priority: []\n");
    let report = rank(
        &home,
        json!([
            {"project":"alpha","tasks":[{"number":1}]},
            {"project":"beta","tasks":[{"number":2}]}
        ]),
        "5",
        true,
    );
    assert!(numbers(&report).is_empty());
    assert_eq!(
        report["notice"],
        "project_priority is empty: every project is excluded"
    );
    assert_eq!(report["warnings"], json!([]));
}

#[test]
fn misspelled_metadata_warns_once_per_key_or_project() {
    let home = ranked_home();
    for (text, bad_name) in [
        ("projets: {alpha: {kind: upkeep}}", "projets"),
        ("projects: {Alpha: {kind: goal, goal: canary}}", "Alpha"),
    ] {
        seed(&home, "work/ranking.yaml", text);
        let report = rank(
            &home,
            json!([{"project":"alpha","tasks":[
            {"number":1,"goal_link":"canary"},{"number":2}]}]),
            "5",
            false,
        );
        let warnings = report["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1);
        let warning = warnings[0].as_str().unwrap();
        assert!(
            warning.contains("work/ranking.yaml") && warning.contains(bad_name),
            "{warning}"
        );
        assert_eq!(report["tasks"][0]["kind"], "upkeep");
    }
}

#[test]
fn only_a_complete_goal_read_can_report_an_empty_queue() {
    let home = ranked_home();
    let mut batches = json!([
        {"project":"gamma","tasks":[{"number":7}]},
        {"project":"beta","tasks":[]},
        {"project":"alpha","tasks":[{"number":8,"blocked":true,"goal_link":"example"}]}
    ]);
    let report = rank(&home, batches.clone(), "5", true);
    assert_eq!(
        report["notice"],
        "Goal queue empty. Unused goal slots stay open."
    );
    batches[2]["tasks"][0]["number"] = json!("canary");
    let bad = rank(&home, batches.clone(), "5", true);
    assert_eq!(numbers(&bad), [7]);
    let notice = bad["notice"].as_str().unwrap();
    for term in ["alpha", "task 1", "could not be read", "read it again"] {
        assert!(notice.contains(term), "{notice}");
    }
    batches[2] = json!({"project":"alpha","error":true});
    let failed = rank(&home, batches.clone(), "5", true);
    assert_eq!(numbers(&failed), [7]);
    let notice = failed["notice"].as_str().unwrap();
    assert!(notice.contains("alpha") && notice.contains("read it again"));
    batches.as_array_mut().unwrap().pop();
    let missing = rank(&home, batches, "5", true);
    assert!(missing["notice"].as_str().unwrap().contains("alpha"));
}

fn check_damaged_yaml(file: &str) {
    let home = ranked_home();
    seed(&home, file, "broken: [");
    let report = rank(
        &home,
        json!([{"project":"alpha","tasks":[{"number":2},{"number":1,"urgent":true}]}]),
        "5",
        true,
    );
    assert_eq!(numbers(&report), [2, 1]);
    let notice = report["notice"].as_str().unwrap();
    assert!(notice.contains("could not be read"), "{notice}");
    assert!(
        notice.contains(&format!("careerbrew data show {file} --keys")),
        "{notice}"
    );
    assert!(!notice.contains("set project_priority") && !notice.contains("write projects"));
}

#[test]
fn unreadable_project_settings_name_the_read_check() {
    check_damaged_yaml("settings.yaml");
}

#[test]
fn unreadable_ranking_names_the_read_check() {
    check_damaged_yaml("work/ranking.yaml");
}

#[test]
fn malformed_availability_warns_by_number_and_stays_excluded() {
    let home = ranked_home();
    let report = rank(
        &home,
        json!([{"project":"alpha","tasks":[
            {"number":21,"blocked":"false"},{"number":22,"assigned":null},
            {"number":23,"assignees":null},{"number":24,"state":null},
            {"number":25,"open_pr":"false"},{"number":26,"blocked":true},
            {"number":27,"state":"CLOSED"},{"number":28,"goal_link":"example"}
        ]}]),
        "5",
        true,
    );
    assert_eq!(numbers(&report), [28]);
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 5);
    for (i, key) in ["blocked", "assigned", "assignees", "state", "open_pr"]
        .iter()
        .enumerate()
    {
        let warning = warnings[i].as_str().unwrap();
        assert!(
            warning.contains(*key) && warning.contains(&(i + 21).to_string()),
            "{warning}"
        );
    }
}

#[test]
fn no_ranking_file_names_the_first_edit() {
    let home = fixture();
    seed(&home, "settings.yaml", "project_priority: [alpha]\n");
    let report = rank(
        &home,
        json!([{"project":"alpha","tasks":[{"number":1},{"number":2}]}]),
        "5",
        true,
    );
    assert_eq!(numbers(&report), [1]);
    assert!(report["notice"]
        .as_str()
        .unwrap()
        .contains("careerbrew data edit work/ranking.yaml"));
}

#[test]
fn retired_word_explains_once_then_runs_the_plain_brief() {
    let home = brief_home();
    let old = brief(&home, "setup", false);
    assert_eq!(
        old,
        format!(
            "`/work` does the setup itself.\n{}",
            brief(&home, "", false)
        )
    );
}

fn display_home(script: &str) -> common::Home {
    let mut home = brief_home();
    seed(&home, "machine.yaml", "role: corporate\n");
    common::fake_tools(
        &mut home,
        &[("visit-display", script), ("security", "exit 0")],
    );
    home
}

fn wait_for(condition: impl Fn() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !condition() {
        assert!(
            std::time::Instant::now() < end,
            "daily worker did not reach the expected state"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn stalled_check_leaves_the_brief_and_other_results_available() {
    let home = display_home(
        r#"
report=$(/bin/cat)
case "$report" in
  *"careerbrew work tokens did not finish. Run it in your terminal."*"careerbrew metrics field --handovers"*"careerbrew plugin list: 0 parts"*"careerbrew work measure failed"*"Only you decide"*) exit 0;;
  *) exit 1;;
esac"#,
    );
    seed(&home, "work/measure/baseline.json", "{bad");
    std::fs::write(home.data.with_file_name("stall-tokens"), "").unwrap();
    let text = brief(&home, "", false);
    assert!(text.starts_with("Corporate machine:"));
    assert!(text.contains("work-day:"));
    assert!(!text.contains("did not finish"));
    let marker = home.data.join("work/visit-date.json");
    assert!(!marker.exists());
    wait_for(|| marker.exists());
    assert!(!home.data.join("work/measure/daily.json").exists());
}

#[test]
fn failed_display_retries_with_one_local_hint() {
    let mut home = display_home(
        r#"/bin/cat >/dev/null
: > "$CAREERBREW_HOME/attempt"
exit 1"#,
    );
    seed(&home, "work/measure/baseline.json", "{bad");
    seed(&home, "work/connectors.yaml", "connectors: [");
    let text = brief(&home, "", false);
    assert!(text.contains("Cannot read work/connectors.yaml."));
    wait_for(|| home.data.join("attempt").exists() && worker_idle(&home));
    let marker = home.data.join("work/visit-date.json");
    assert!(!marker.exists());
    common::fake_tools(&mut home, &[("visit-display", "/bin/cat >/dev/null")]);
    let retry = brief(&home, "", false);
    assert_eq!(retry.matches("The daily checks could not be shown. Run careerbrew work measure in your terminal.").count(), 1);
    wait_for(|| marker.exists());
    assert!(!brief(&home, "", false).contains("could not be shown"));
}

fn worker_idle(home: &common::Home) -> bool {
    std::fs::File::open(home.data.join("work/visit.lock")).is_ok_and(|file| file.try_lock().is_ok())
}

#[test]
fn damaged_visit_records_name_the_file_and_keep_the_brief() {
    for (file, bad_value) in [
        ("work/visit-date.json", r#""not a date""#),
        ("work/visit-pending.json", "42"),
    ] {
        let home = display_home("exit 1");
        let path = home.data.join(file);
        for contents in ["{bad", bad_value, "null", ""] {
            seed(&home, file, contents);
            if contents.is_empty() {
                std::fs::remove_file(&path).unwrap();
                std::fs::create_dir(&path).unwrap();
            }
            let text = brief(&home, "", false);
            assert!(text.contains("work-day:"));
            let hint = format!("Cannot read {file}. Remove it and run /work again.");
            assert_eq!(
                text.lines().filter(|line| *line == hint).count(),
                1,
                "{text}"
            );
        }
        std::fs::remove_dir(path).unwrap();
        assert!(!brief(&home, "", false).contains(&format!("Cannot read {file}")));
        wait_for(|| home.data.join("work/visit-pending.json").exists() && worker_idle(&home));
    }
}

#[test]
fn finishing_a_visit_stops_only_the_stalled_readers_group() {
    use std::process::{Command, Stdio};
    let mut home = display_home("/bin/cat >/dev/null");
    seed(&home, "work/measure/baseline.json", "{bad");
    std::fs::write(home.data.with_file_name("stall-tokens"), "").unwrap();
    common::fake_tools(
        &mut home,
        &[(
            "visit-stall",
            r#"
echo $$ > "$CAREERBREW_HOME/reader-child"
exec /bin/sleep 45"#,
        )],
    );
    // This child stays in the caller's group. Closing stdin releases it.
    let mut outside = Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let text = brief(&home, "", false);
    assert!(text.contains("work-day:"));
    wait_for(|| home.data.join("work/visit-date.json").exists() && worker_idle(&home));
    let pid = std::fs::read_to_string(home.data.join("reader-child")).unwrap();
    let pid: i32 = pid.trim().parse().unwrap();
    assert!(pid > 1);
    // SAFETY: signal zero probes existence without sending a signal.
    wait_for(|| unsafe { libc::kill(pid, 0) == -1 } && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH));
    assert!(outside.try_wait().unwrap().is_none());
    drop(outside.stdin.take());
    assert!(outside.wait().unwrap().success());
}

#[test]
fn a_skipped_folder_is_not_a_clean_python_inventory() {
    use careerbrew_setup::plugins::{python_form, Installed};
    let home = brief_home();
    let root = home.home.join("sample-plugin");
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    let scan = python_form(&[Installed {
        root,
        name: "sample".into(),
        entry: json!({}),
        manifest: json!({}),
    }]);
    assert_eq!(
        careerbrew_cli::steps::work_visit::inventory(&scan),
        "careerbrew plugin list: scan not complete, 0 parts found so far still need Python"
    );
}

#[test]
fn concurrent_starts_display_once_and_keep_results_off_both_streams() {
    let mut home = display_home(
        r#"
report=$(/bin/cat)
case "$report" in
  *"careerbrew work tokens"*"careerbrew metrics field --handovers"*"careerbrew plugin list: 0"*"careerbrew work measure failed"*"Only you decide"*) ;;
  *) exit 1;;
esac
echo x >> "$CAREERBREW_HOME/displays"
while [ ! -e "$CAREERBREW_HOME/ok" ]; do
  [ -d "$CAREERBREW_HOME" ] || exit 1
  /bin/sleep 0.05
done"#,
    );
    let marker = home.data.join("work/visit-date.json");
    seed(&home, "machine.yaml", "role: personal\n");
    brief(&home, "", false);
    assert!(!home.data.join("work/visit.lock").exists());
    seed(&home, "machine.yaml", "role: corporate\n");
    seed(
        &home,
        "work/connectors.yaml",
        "connectors:\n- kind: github\n  token: keychain:careerbrew.p-123456.example\n",
    );
    seed(&home, "work/measure/baseline.json", "{bad");
    common::fake_tools(&mut home, &[("security", "exit 44")]);
    let start = || {
        let result = common::native_command(&home, &["work", "brief"])
            .env("USER", "synthetic")
            .output()
            .unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.starts_with("Corporate machine:"));
        assert!(text.contains("work-day:"));
        for stream in [&text, &String::from_utf8(result.stderr).unwrap()] {
            assert!(!stream.contains("Only you decide"));
            assert!(!stream.contains("work measure failed"));
        }
        text
    };
    let first = start();
    assert_eq!(
        first
            .matches("careerbrew secret set careerbrew.p-123456.example")
            .count(),
        1
    );
    let displays = home.data.join("displays");
    wait_for(|| displays.exists());
    assert!(!marker.exists());
    assert!(!worker_idle(&home));
    assert!(!start().contains("could not be shown"));
    seed(&home, "ok", "");
    wait_for(|| worker_idle(&home));
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(marker).unwrap()).unwrap(),
        "2026-11-20"
    );
    common::fake_tools(&mut home, &[("security", "exit 0")]);
    assert!(!brief(&home, "", false).contains("careerbrew secret set"));
    assert_eq!(std::fs::read_to_string(&displays).unwrap(), "x\n");
    seed(&home, "work/visit-date.json", r#""2026-11-19""#);
    brief(&home, "", false);
    wait_for(|| std::fs::read_to_string(&displays).unwrap() == "x\nx\n" && worker_idle(&home));
}

#[test]
fn ask_once_for_the_first_missing_key_and_skip_completed_inputs() {
    use careerbrew_cli::steps::work_visit::question;
    let config = serde_json::json!({"connectors":[
        {"token":"keychain:demo.one"},
        {"token":"keychain:demo.two"},
        {"token":"keychain:demo.three"}
    ]});
    assert_eq!(
        question(&config, |key| Some(key.ends_with(".one"))).unwrap(),
        "Can you run `careerbrew secret set demo.two` in your terminal and type the token there?"
    );
    assert!(question(&config, |_| Some(true)).is_none());
}

#[test]
fn bare_worker_start_reports_both_required_options() {
    let home = brief_home();
    let output = common::native_command(&home, &["work", "start"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let error = stderr
        .lines()
        .find(|line| line.contains(": error:"))
        .unwrap();
    assert!(
        error.contains("--host") && error.contains("--issue"),
        "{stderr}"
    );
}

#[test]
fn worker_start_prints_only_reviewed_launches() {
    use careerbrew_cli::steps::work_start::checked;
    let home = brief_home();
    for host in ["codex", "claude"] {
        let start = |issue: &str| {
            common::native_command(&home, &["work", "start", "--host", host, "--issue", issue])
                .output()
                .unwrap()
        };
        let result = start("42");
        assert!(result.status.success(), "{:?}", result.stderr);
        let text = String::from_utf8(result.stdout).unwrap();
        let (line, message) = text.split_once('\n').unwrap();
        assert!(message.chars().count() <= 4000);
        assert!(
            message.contains("#42") && message.contains("skills/careerbrew-work-plan/SKILL.md")
        );
        assert!(message.contains("local-gate") && message.contains("fresh review"));
        assert!(line.ends_with(&format!("'{}'", message.trim_end())));
        let flags = line
            .strip_suffix(&format!(" '{}'", message.trim_end()))
            .unwrap();
        assert!(checked(host, flags));
        assert!(
            !checked(host, host),
            "old start loads all servers and skills"
        );
        for bad in [
            "--disable hooks",
            "--sandbox danger-full-access",
            "--ask-for-approval never",
            "--dangerously-skip-permissions",
        ] {
            assert!(!checked(host, &format!("{flags} {bad}")));
        }
        if host == "codex" {
            assert!(flags.contains("skills.include_instructions=false"));
            assert!(flags.contains("mcp_servers.$name.enabled=false"));
            assert!(flags.contains("--disable apps"));
        } else {
            assert!(flags.contains("--disable-slash-commands"));
            assert!(flags.contains("--strict-mcp-config"));
            assert!(flags.contains("Bash,Read,Edit,Write"));
        }
        for bad in ["0", "-1", "2;echo", "--disable"] {
            let result = start(bad);
            assert!(!result.status.success() && result.stdout.is_empty());
        }
    }
}

#[test]
fn worker_inventory_cannot_add_flags() {
    // The builder and checker share INVENTORY. Inspect the printed shell instead.
    let home = brief_home();
    let out = common::native_command(
        &home,
        &["work", "start", "--host", "codex", "--issue", "42"],
    )
    .output()
    .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let (inventory, _) = text
        .rsplit_once(r#"set -- "$@" -c "mcp_servers.$name.$transport""#)
        .unwrap();
    let (_, inventory) = inventory.split_once("mcp list --json | ").unwrap();
    assert!(!inventory.contains("set --"));
    // Only jq takes flags. The server name pattern also has literal dashes.
    let body = inventory.strip_prefix("jq -er ").unwrap();
    assert!(!body.replacen("^[A-Za-z0-9_-]+$", "", 1).contains('-'));
}

#[test]
fn worker_output_refuses_inserted_switches_before_printing() {
    use careerbrew_cli::steps::work_start::checked_output;
    let home = brief_home();
    for host in ["codex", "claude"] {
        let run =
            common::native_command(&home, &["work", "start", "--host", host, "--issue", "42"])
                .output()
                .unwrap();
        assert!(run.status.success());
        let printed = String::from_utf8(run.stdout).unwrap();
        assert_eq!(checked_output(host, &printed).stdout, printed);
        if host == "codex" {
            for prefix in ["codex --disable apps mcp", r#"set -- "$@""#] {
                let bad = printed.replacen(prefix, &format!("{prefix} -a never"), 1);
                assert_eq!(checked_output(host, &bad).code, 2);
            }
        }
        let start = if host == "codex" {
            "exec codex "
        } else {
            "claude "
        };
        for switch in [
            "-a never",
            "--ask-for-approval=never",
            "-s danger-full-access",
            "--sandbox danger-full-access",
            "--dangerously-bypass-approvals-and-sandbox",
            "--disable hooks",
            "-c features.hooks=false",
            "-c approval_policy=never",
            "-c sandbox_mode=danger-full-access",
            "--ignore-user-config",
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "--permission-mode bypassPermissions",
            "--settings {}",
            "--bare",
            "--no-hooks",
            "--disable-hooks",
            "--unknown",
        ] {
            let changed = printed.replacen(start, &format!("{start}{switch} "), 1);
            assert_ne!(changed, printed);
            let refused = checked_output(host, &changed);
            assert_eq!(refused.code, 2, "{host} accepted {switch}");
            assert!(refused.stdout.is_empty());
        }
    }
}

#[test]
fn worker_model_and_effort_follow_each_host() {
    use careerbrew_cli::steps::work_start::checked_output;
    let home = brief_home();
    for (host, model, effort) in [
        ("codex", "-m a.B-2_3", "-c model_reasoning_effort=high"),
        ("claude", "--model a.B-2_3", "--effort high"),
    ] {
        for options in [
            &["--model", "a.B-2_3", "--effort", "high"][..],
            &["--model", "a.B-2_3"],
            &["--effort", "high"],
        ] {
            let out =
                common::native_command(&home, &["work", "start", "--host", host, "--issue", "7"])
                    .args(options)
                    .output()
                    .unwrap();
            assert!(out.status.success(), "{out:?}");
            let text = String::from_utf8(out.stdout).unwrap();
            let (line, message) = text.split_once('\n').unwrap();
            assert_eq!(line.contains(model), options.contains(&"--model"));
            assert_eq!(line.contains(effort), options.contains(&"--effort"));
            assert!(
                message.contains("Only in careerbrew with worker merging enabled")
                    && message.contains("mark your own PR ready")
            );
            assert!(!message.contains("coordinator approval"));
            assert_eq!(checked_output(host, &text).stdout, text);
            let value = if options.contains(&"--model") {
                "a.B-2_3"
            } else {
                "high"
            };
            let bad = text.replacen(value, &format!("{value} --disable hooks"), 1);
            assert_eq!(checked_output(host, &bad).code, 2);
        }
    }
}

#[test]
fn worker_refusals_explain_the_next_step_without_echoing_input() {
    for (host, issue, options, reason) in [
        ("claude", "0", &[][..], "positive issue"),
        ("other", "7", &[], "unknown host"),
        ("codex", "7", &["--model", "x;echo"], "invalid model"),
        ("claude", "7", &["--model=-x"], "invalid model"),
        ("claude", "7", &["--model", "x --bare"], "invalid model"),
        ("codex", "7", &["--effort", "other"], "unknown effort"),
        ("claude", "7", &["--effort", "ultra"], "unknown effort"),
    ] {
        let home = brief_home();
        let out =
            common::native_command(&home, &["work", "start", "--host", host, "--issue", issue])
                .args(options)
                .output()
                .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(reason), "{err}");
        assert!(!err.contains("x;echo"));
    }
    for term in [Some("review"), Some("session"), Some("gate"), None] {
        let home = brief_home();
        let path = home.data.join("sensitive-terms.txt");
        if let Some(word) = term {
            std::fs::write(path, format!("{word}\n")).unwrap();
        } else {
            std::fs::create_dir(path).unwrap();
        }
        let out =
            common::native_command(&home, &["work", "start", "--host", "codex", "--issue", "7"])
                .output()
                .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(err.lines().count(), 1);
        if let Some(word) = term {
            assert!(
                err.contains("CAREERBREW_WORK_LEGACY=1") && !err.contains(word),
                "{err}"
            );
        } else {
            assert!(
                err.contains("private term check unavailable")
                    && err.contains("CAREERBREW_WORK_LEGACY=1"),
                "{err}"
            );
        }
    }
}

fn git(root: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .env("GIT_COMMITTER_DATE", "2026-12-22T02:00:00Z")
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn measure_help_lists_the_recording_option() {
    let output = common::native_command(&fixture(), &["work", "measure", "--help"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("--record-merge"));
}

fn record(home: &common::Home, repo: &std::path::Path, step: &str) -> std::process::Output {
    common::native_command(home, &["work", "measure", "--record-merge", step])
        .env("CAREERBREW_NATIVE_REPO", repo)
        .output()
        .unwrap()
}

fn review_history(message: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["commit", "--allow-empty", "-m", message]);
    git(repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    dir
}

fn assert_no_delivery(message: &str, step: &str) {
    let home = fixture();
    let dir = review_history(message);
    let result = record(&home, dir.path(), step);
    assert!(
        !result.status.success(),
        "unexpected delivery for {message}"
    );
    let reason = String::from_utf8_lossy(&result.stderr);
    assert!(
        reason.contains("no merge") && reason.contains("older") && reason.contains("shallow"),
        "{reason}"
    );
    assert!(!home.data.join("work/measure/merges.json").exists());
}

#[test]
fn squash_prose_is_not_a_plan_delivery() {
    assert_no_delivery(
        "docs: describe the reader (#99)\n\n- reuses the reader from the plan (#3159)",
        "0",
    );
}

#[test]
fn reverted_title_is_not_a_plan_delivery() {
    assert_no_delivery(r#"Revert "feat: brief (#3160)""#, "2");
}

#[test]
fn only_trailing_plan_tags_count() {
    assert_no_delivery("fix: reuse (#3159) in another change (#99)", "0");
    let home = fixture();
    let dir = review_history("fix(cli): repair the reader (#3159) (#99)");
    assert!(record(&home, dir.path(), "0").status.success());
}

#[test]
fn unreadable_merges_do_not_suggest_restoring_a_backup() {
    let home = fixture();
    let dir = review_history("fix: reader (#3159)");
    let file = home.data.join("work/measure/merges.json");
    // A directory gives a deterministic read failure even as root.
    std::fs::create_dir_all(&file).unwrap();
    let result = record(&home, dir.path(), "0");
    assert!(!result.status.success());
    let reason = String::from_utf8_lossy(&result.stderr);
    assert!(reason.contains("cannot read merges.json"), "{reason}");
    assert!(!reason.contains("damaged") && !reason.contains("backup"));
    assert!(file.is_dir());
}

#[test]
fn deployed_history_records_squashes_and_side_commits_once() {
    let home = fixture();
    seed(&home, "settings.yaml", "timezone: America/Toronto\n");
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(
        repo,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "batch (#99)\n\n* feat: first (#3159) (#80)",
        ],
    );
    let squash = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["checkout", "-qb", "topic"]);
    git(
        repo,
        &["commit", "--allow-empty", "-m", "second\n\nRefs #3159"],
    );
    git(repo, &["checkout", "-q", "main"]);
    git(
        repo,
        &["merge", "--no-ff", "topic", "-m", "Merge pull request #101"],
    );
    let merge = git(repo, &["rev-parse", "HEAD"]);
    git(
        repo,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "later (#102)",
            "-m",
            "See #3158 for background. Also discussed (#3159).",
        ],
    );
    // The deployed commit may be detached and older than the tracking ref.
    git(
        repo,
        &["commit", "--allow-empty", "-m", "future (#3159) (#103)"],
    );
    git(repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(repo, &["checkout", "-q", "--detach", "HEAD^"]);
    let folder = home.home.join(".local/state/revamp");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("workers.tsv"),
        "2026-12-20\tworker\tcareerbrew#3159\tworking\n",
    )
    .unwrap();
    let file = home.data.join("work/measure/merges.json");
    let result = record(&home, repo, "0");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let before = std::fs::read(&file).unwrap();
    assert!(record(&home, repo, "0").status.success());
    assert_eq!(before, std::fs::read(&file).unwrap());
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let rows: Vec<Value> =
        serde_json::from_str(&store.read_text(&file, None, false).unwrap().unwrap()).unwrap();
    assert_eq!(rows.len(), 2);
    for sha in [squash, merge] {
        let row = rows.iter().find(|r| r["commit"] == sha).unwrap();
        assert_eq!(row["day"], "2026-12-21");
        assert_eq!(row["inside"], true);
    }
    for (step, reason) in [("1", "no merge"), ("14", "0 to 13")] {
        let output = record(&home, repo, step);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(reason));
    }
    assert_eq!(before, std::fs::read(&file).unwrap());
    for bad in ["{cut", "[{}]"] {
        std::fs::write(&file, bad).unwrap();
        let result = record(&home, repo, "0");
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("merges.json is damaged"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
    }
    git(repo, &["commit", "--allow-empty", "-m", "local (#3159)"]);
    let refused = record(&home, repo, "0");
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("main"));
}

#[test]
fn settings_find_only_matching_tooling_two_levels_down() {
    use std::os::unix::fs::PermissionsExt;
    let home = fixture();
    let root = home.home.join("projects");
    let tool = root.join("group/agentbrew");
    let bin = tool.join("revamp/bin");
    std::fs::create_dir_all(&bin).unwrap();
    git(&tool, &["init", "-q", "-b", "main"]);
    git(
        &tool,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/example/other.git",
        ],
    );
    let script = bin.join("upkeep-report");
    std::fs::write(&script,r#"#!/bin/sh
echo '{"weeks":[{"start":"2026-12-21","complete":true,"owner_minutes_source":"measured","owner_minutes":37}]}'
"#).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    seed(
        &home,
        "settings.yaml",
        "indie_roots: ~/projects\nindie_repos: agentbrew\n",
    );
    assert_eq!(measure(&home)["owner_minutes_week"], "no data");
    git(
        &tool,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/example/agentbrew.git",
        ],
    );
    let report = measure(&home);
    assert!(!report.to_string().contains(root.to_str().unwrap()));
    assert_eq!(report["owner_minutes_week"].as_f64(), Some(37.0));
    let output = common::native_command(&home, &["work", "measure", "--json"])
        .env("CAREERBREW_AGENTBREW_CHECKOUT", root.join("missing"))
        .output()
        .unwrap();
    let overridden: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(overridden["owner_minutes_week"], "no data");
    seed(
        &home,
        "settings.yaml",
        "indie_roots: ~/projects\nindie_repos: elsewhere\n",
    );
    assert_eq!(measure(&home)["owner_minutes_week"], "no data");
}

#[test]
fn goal_share_without_recorded_starts_says_so() {
    let report = measure(&fixture());
    for key in ["goal_percent", "goal_percent_without_rebuild"] {
        assert_eq!(report[key], "no data", "{key}");
        assert_eq!(
            report[format!("{key}_reason")],
            format!("{key}: no plan starts recorded yet")
        );
    }
}

#[test]
fn watcher_returns_need_a_later_finish_and_never_certify_a_worker_handover() {
    let h = fixture();
    strict("2026-12-30T12:00:00+00:00");
    deploy(&h, 6);
    let missing = step_report(&h, "6", None);
    assert_eq!(missing["repairs_ok"], "no data");
    assert!(missing["repairs_ok_reason"]
        .as_str()
        .unwrap()
        .contains("board"));
    let mut rows = String::new();
    let mut id = 0;
    for issue in 1..=5 {
        for (kind, number, chat, host, text) in [
            ("claim", 1, "a", "codex", ""),
            if issue == 5 {
                ("handover", 1, "a", "codex", "checkpoint")
            } else {
                (
                    "handover",
                    1,
                    "@watcher",
                    "watcher",
                    "The worker process ended. Return this task to the queue.",
                )
            },
            ("claim", 2, "b", "codex", ""),
            ("finished", 2, "b", "codex", ""),
        ] {
            if issue == 4 && number == 2 {
                break;
            }
            id += 1;
            let row = json!({"id":format!("b{id}"),"kind":kind,"task":format!("issue:sample/one#{issue}"),
                "number":number,"chat":chat,"host":host,"process":null,"at":"2026-12-03T12:00:00Z","text":text,"answers":null});
            rows.push_str(&format!("{row}\n"));
        }
    }
    seed(&h, "work/board.jsonl", &rows);
    assert_eq!(step_report(&h, "6", None)["repairs_ok"], 3);
    // The fourth issue returns twice before one finish.
    for (kind, number, chat, host, text) in [
        ("claim", 2, "b", "codex", ""),
        ("handover", 2, "@watcher", "watcher", "Worker stopped."),
        ("claim", 3, "c", "codex", ""),
        ("finished", 3, "c", "codex", ""),
    ] {
        id += 1;
        let row = json!({"id":format!("b{id}"),"kind":kind,"task":"issue:sample/one#4",
            "number":number,"chat":chat,"host":host,"process":null,"at":"2026-12-03T12:00:00Z","text":text,"answers":null});
        rows.push_str(&format!("{row}\n"));
    }
    seed(&h, "work/board.jsonl", &rows);
    assert_eq!(step_report(&h, "6", None)["repairs_ok"], 5);
    deploy(&h, 4);
    assert_eq!(step_report(&h, "4", None)["handover_on_board"], 0);
}

#[test]
fn handover_days_follow_claim_order_even_when_the_clock_moves_back() {
    let h = fixture();
    strict("2026-12-30T12:00:00+00:00");
    deploy(&h, 4);
    let read = || step_report(&h, "4", None);
    assert_eq!(read()["handover_on_board"], "no data");
    let mut rows = String::new();
    for (id, kind, n, chat, date) in [
        (1, "claim", 1, "a", 2),
        (2, "handover", 1, "a", 3),
        (3, "claim", 2, "b", 2),
        // The previous process died without handing over.
        (4, "claim", 3, "c", 5),
        (5, "handover", 3, "c", 8),
        (6, "claim", 4, "d", 7),
        (7, "handover", 4, "d", 16),
        (8, "claim", 5, "e", 10),
        (9, "finished", 5, "e", 10),
        (10, "claim", 6, "f", 11),
    ] {
        let text = if kind == "handover" { "checkpoint" } else { "" };
        let row = json!({"id":format!("b{id}"),"kind":kind,"task":"issue:sample/one#42",
            "number":n,"chat":chat,"host":"codex","process":null,"at":format!("2026-12-{date:02}T12:00:00Z"),"text":text,"answers":null});
        rows.push_str(&format!("{row}\n"));
    }
    seed(&h, "work/board.jsonl", &rows);
    assert_eq!(read()["handover_on_board"], 2);
    let paired = json!([{"repository":"sample/one","issue":42,"host":"codex","chat":"d","tokens":100,"saved":"2026-12-16T12:00:00Z","text":"checkpoint"}]);
    seed(&h, "day/chat-notes.json", &paired.to_string());
    assert_eq!(read()["handover_on_board"], 2);
    seed(&h, "day/chat-notes.json", "[broken");
    assert_eq!(read()["handover_on_board"], "no data");
    let legacy = common::native_command(&h, &["work", "measure", "--step", "4", "--json"])
        .env("CAREERBREW_WORK_LEGACY", "1")
        .output()
        .unwrap();
    let old: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(old["handover_on_board"], "no data");
    assert_eq!(
        old["handover_on_board_reason"],
        "handover_on_board: no board handover receipt"
    );
    // The clock is December 30. No chat save has pruned the store.
    let offline = |date| json!({"repository":"sample/one","issue":42,"host":"codex","chat":"f","tokens":100,"saved":format!("2026-12-{date}T12:00:00Z"),"text":"offline"});
    seed(&h, "day/chat-notes.json", &json!([offline(15)]).to_string());
    assert_eq!(read()["handover_on_board"], 2);
    seed(&h, "day/chat-notes.json", &json!([offline(17)]).to_string());
    assert_eq!(read()["handover_on_board"], 0);
    seed(&h, "work/board.jsonl", &format!("{rows}broken\n"));
    let damaged = read();
    assert_eq!(damaged["handover_on_board"], "no data");
    assert!(damaged["handover_on_board_reason"]
        .as_str()
        .unwrap()
        .contains("damaged"));
}
