//! Native command contract for "work.measure" (US-3159).
mod common;

use careerbrew_cli::steps::{
    work_measure::guards,
    work_measure_chats::{current, freeze},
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
fn lower_cost_fails_when_change_size_drops_twenty_one_percent() {
    let saved = json!({"cost_per_merge":10,"lines_per_merge":100});
    for (lines, red) in [(79, 1), (80, 0)] {
        let mut report = json!({"cost_per_merge":9,"lines_per_merge":lines});
        guards(&mut report, &saved);
        assert_eq!(report["cost_guard_red"], red);
    }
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
            assert!(args.ends_with(&["--", "fixture"]));
            batch()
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
    assert_eq!(read()["lines_per_merge"].as_f64(), Some(3.0));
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
    assert_eq!(numbers(&rank(&home, data, "10", false)), [4, 5]);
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
