//! Recorded Python answers for more Part D test cases (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;

use common::{base, repo, Setup};
use serde_json::{json, Value};
use std::process::Command;

const NOW: &str = "2026-12-07T10:00:00";
const SETTINGS: &str = "timezone: Etc/UTC\n";
// The in-process web front reads the home and clock from its environment.
static WEB_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn home(id: &'static str) -> common::Home {
    home_with(id, &[])
}

fn home_with(id: &'static str, files: &[(&'static str, &'static str)]) -> common::Home {
    let mut seeded = vec![(".plaintext", ""), ("settings.yaml", SETTINGS)];
    seeded.extend_from_slice(files);
    let mut home = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files: seeded.leak(),
    });
    common::native_checkout(&mut home);
    home
}

#[test]
fn an_interview_guide_names_its_review_date_only_when_known() {
    common::strict_here(NOW);
    let home = home("guide-date");
    for (name, checked) in [("Stripe", true), ("Nobody Inc", false)] {
        let args = ["interview", name, "--show"];
        oracle::job_case(&home, &args, true, name);
        let got = common::observe(&home, &args, &common::Side::Native);
        assert_eq!(got.code, Some(0));
        assert_eq!(got.stdout.contains("Loop checked:"), checked);
        if checked {
            assert!(got.stdout.contains("Loop checked: 2026-10-18"));
        }
    }
}

#[test]
fn a_prep_story_needs_every_star_field_and_counts_each_competency_once() {
    common::strict_here(NOW);
    let complete = json!({"situation":"situation", "action":"action", "result":"result"});
    let mut legacy = complete.clone();
    legacy["competencies"] = json!(["leadership", " Leadership", "LEADERSHIP ", "conflict", " "]);
    for field in ["situation", "action", "result"] {
        let mut incomplete = complete.clone();
        incomplete[field] = json!(" \t");
        incomplete["competencies"] = json!(["ownership"]);
        let mut rows = vec![legacy.clone(); 5];
        rows.push(incomplete);
        let stories = json!({"stories": rows}).to_string();
        let home = home_with(field, &[("prep/stories.yaml", stories.leak())]);
        let args = ["prep", "check", "Amazon", "--json"];
        oracle::job_case(&home, &args, true, field);
        let got = common::observe(&home, &args, &common::Side::Native);
        assert_eq!(got.code, Some(0));
        let result: Value = serde_json::from_str(&got.stdout).unwrap();
        let gate = result["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "behavioral:stories")
            .unwrap();
        assert_eq!(gate["done"], false, "{field}: {gate}");
        assert!(
            gate["text"]
                .as_str()
                .unwrap()
                .contains("now 5 stories, 2 competencies"),
            "{field}: {gate}"
        );
        let hint = gate["action"].as_str().unwrap().split('`').nth(1).unwrap();
        let words = shlex::split(hint).unwrap();
        assert_eq!(&words[..3], ["careerbrew", "prep", "story"]);
        assert!(!words[3].is_empty() && words[3] != "add");
        for option in ["--competencies", "--situation", "--action", "--result"] {
            assert!(
                words.windows(2).any(|pair| pair[0] == option
                    && !pair[1].is_empty()
                    && !pair[1].starts_with("--")),
                "{option}: {hint}"
            );
        }
        let command = words[1..].iter().map(String::as_str).collect::<Vec<_>>();
        let saved = common::observe(&home, &command, &common::Side::Native);
        assert_eq!(saved.code, Some(0), "{hint}: {saved:?}");
    }
}

#[test]
fn standup_settings_validate_values_and_keep_the_saved_owner_names() {
    common::strict_here(NOW);
    let home = home("standup-settings");
    let (shown, _) =
        oracle::compare_live(&home, &["config", "show"], true, "standup settings table");
    for (key, bad) in [
        ("standup_time", "25:00"),
        ("standup_tz", "Mars/Base"),
        ("standup_minutes", "0"),
        ("standup_days", "7"),
    ] {
        assert!(shown.stdout.contains(key), "missing {key}");
        let (got, _) = oracle::compare_live(&home, &["config", "set", key, bad], true, key);
        assert_ne!(got.code, Some(0), "{key} accepted {bad}");
    }
    assert!(shown.stdout.contains("standup_me"));
    for (key, value) in [
        ("standup_tz", "Europe/Berlin"),
        ("standup_me", "Jane Doe, jane@example.com"),
    ] {
        let (got, _) = oracle::compare_live(&home, &["config", "set", key, value], true, key);
        assert_eq!(got.code, Some(0), "{key}: {got:?}");
    }
}

#[test]
fn the_pm_preview_keeps_an_unchecked_note_for_the_owner() {
    common::strict_here(NOW);
    let home = home_with("pm-preview", &[("work/tasks.yaml", concat!(
        "tasks:\n- id: t001\n  title: Fix the failed exports\n  status: open\n  impact: 4\n  urgency: 4\n  estimate_h: 1\n",
        "  expected_impact: {hypothesis: fewer failed exports, who: SYNTHETICWHY, metric: failed exports per day}\n",
        "  measured_impact: {result: 'Not sure: support seems happier', at: '2026-12-07T09:00:00+00:00', evidence: []}\n",
    ))]);
    let args = ["day", "send"];
    let shown = |got: common::Observed| {
        assert_eq!(got.code, Some(2), "{got:?}");
        let (body, notes) = got
            .stdout
            .split_once("Why it matters (for you only, never sent):")
            .expect(&got.stdout);
        assert!(!body.contains("SYNTHETICWHY"));
        let note = notes
            .lines()
            .find(|line| line.contains("SYNTHETICWHY"))
            .unwrap()
            .trim();
        assert!(
            note.contains("Other: Not sure: helps SYNTHETICWHY"),
            "{note}"
        );
        assert!(
            note.contains("measured by failed exports per day"),
            "{note}"
        );
        assert!(!note.contains("checked"), "{note}");
        json!(note)
    };
    let expected = oracle::answer("owner-pm-preview", oracle::start(&home, &args), || {
        shown(common::observe_tty(&home, &args, &common::Side::Python))
    });
    assert_eq!(shown(common::native_terminal(&home, &args)), expected);
    let agent = common::observe(&home, &args, &common::Side::Native);
    assert_eq!(agent.code, Some(2), "{agent:?}");
    assert!(agent.stdout.contains("why it matters: 1 note"));
    assert!(!agent.stdout.contains("SYNTHETICWHY"));
}

#[test]
fn the_indie_board_puts_a_project_that_needs_attention_first() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    let home = home("indie-attention");
    let checkout = home._dir.path().join("sample-project");
    std::fs::create_dir(&checkout).unwrap();
    let bets = format!(
        "bets:\n  a-soon: {{path: '{}'}}\n  z-now: {{path: '{}/missing'}}\n",
        checkout.display(),
        checkout.display()
    );
    let saved = home._dir.path().join("snap/data/indie/bets.yaml");
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(saved, &bets).unwrap();
    common::restore(&home);
    let projection = |body: &Value| {
        body["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| json!([row["id"], row["attention"]["level"]]))
            .collect::<Value>()
    };
    let target = "/api/indie";
    let expected = oracle::answer(
        "indie-attention",
        oracle::start(&home, &["GET", target]),
        || {
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            base(&mut cmd, &home);
            let out = cmd.args(["-c", "import json; from careerbrew.server import indie_view; print(json.dumps(indie_view()))"]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            projection(&serde_json::from_slice(&out.stdout).unwrap())
        },
    );
    assert_eq!(expected, json!([["z-now", "now"], ["a-soon", "soon"]]));
    let native = port_home::Home::new(&[("settings.yaml", SETTINGS), ("indie/bets.yaml", &bets)]);
    let (status, got) = native.get(NOW, target).expect("native Indie board");
    assert_eq!(status, 200);
    assert_eq!(projection(&got), expected);
}

#[test]
fn the_command_center_reads_the_latest_news_as_text_without_writing() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    let inputs = [
        ("goals.yaml", "queue:\n- {title: 'Staff engineer, remote', kind: job-search, date: '2027-04-05'}\n"),
        ("out/reports/job-trends-2026-11-23.html", "<html><title>Old week</title><h2>Changes this week</h2><ul><li>old</li></ul></html>"),
        ("out/reports/job-trends-2026-11-30.html", concat!(
            "<html><head><title>Job trends: Mon Nov 30</title></head><body>",
            "<h2>Changes this week</h2><ul><li>Remote staff roles up</li><li>b</li><li>c</li><li>d</li></ul>",
            "<h2>Companies to watch</h2><p>Northwind</p></body></html>"
        )),
    ];
    let home = home_with("job-news", &inputs);
    let target = "/api/jobs/search";
    let expected = oracle::answer("job-news", oracle::start(&home, &["GET", target]), || {
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &home);
        let out = cmd.args(["-c", "import json; from careerbrew.server import job_search; print(json.dumps(job_search()['news']))"]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    });
    assert_eq!(expected["date"], "2026-11-30");
    assert_eq!(expected["days_old"], 7);
    assert_eq!(expected["title"], "Job trends: Mon Nov 30");
    assert_eq!(
        expected["sections"][0],
        json!({"heading":"Changes this week", "items":["Remote staff roles up", "b", "c"]})
    );
    let native = port_home::Home::new(&inputs);
    native.write("settings.yaml", SETTINGS);
    let before = snapshot(&native.data);
    for _ in 0..2 {
        let (status, got) = native.get(NOW, target).expect("native Command center");
        assert_eq!(status, 200);
        assert_eq!(got["news"], expected);
    }
    assert_eq!(snapshot(&native.data), before);
}

fn snapshot(root: &std::path::Path) -> Vec<(std::path::PathBuf, std::time::SystemTime, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        // Python's files_version excludes the server's web.view event log.
        if path.file_name().is_some_and(|name| name == "logs") && root.ends_with("data") {
            continue;
        }
        if path.is_dir() {
            files.extend(snapshot(&path));
        } else {
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            let data = std::fs::read(&path).unwrap();
            files.push((path, modified, data));
        }
    }
    files.sort_unstable();
    files
}
