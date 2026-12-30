//! Native command contract for "work.measure" (US-3159) and "work.brief" (US-3160).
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
            r#"test "$*" = "issue list --repo sample/project --state open --label roadmap --limit 1 --json number" || exit 1
echo '[{"number":42}]'"#,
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
    assert!(refusal.contains("I do not know `unknown`; tracks: corporate-setup, work-day, job-switch, indie, learn, plan"));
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

fn same_day_error(home: &common::Home, needle: &str) {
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
    same_day_error(&home, "cannot write");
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
