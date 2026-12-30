//! Native command contract for "work.measure" (US-3159).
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
    assert_eq!(measure(&home)["baseline"]["metrics"]["study_days"], 4);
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
    let tool = tempfile::tempdir().unwrap();
    let git = |root: &std::path::Path, args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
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
}
