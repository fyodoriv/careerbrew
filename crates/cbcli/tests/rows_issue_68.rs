//! Cases of `tests/unit/test_issue_68.py` (#2075). Synthetic data only.
//! `wrong_answers_1812c.rs` holds the line order, titles and counted rows.

use careerbrew_projects::{priorities, project_priority};
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use chrono::NaiveDate;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const PRIORITY: &str =
    "billing=PROJ-*|acme/billing|*billing*, tooling=*/agentbrew|*/dotfiles|*/minsky";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A synthetic plain home.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(temp.path(), "settings.yaml", "timezone: Etc/UTC\n");
    temp
}

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join("data").join(name)).unwrap_or_default()
}

fn settings(home: &Path, priority: &str) {
    let items: String = priority
        .split(", ")
        .map(|item| format!("- {item}\n"))
        .collect();
    let text = format!("timezone: Etc/UTC\nrun_pages: false\nproject_priority:\n{items}");
    put(home, "settings.yaml", &text);
}

/// The exit code, stdout, and stderr.
fn run(home: &Path, now: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(repo())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn ok(home: &Path, now: &str, args: &[&str]) -> String {
    let (code, out, err) = run(home, now, args);
    assert_eq!(code, Some(0), "{args:?}: {out}{err}");
    out
}

fn row(id: &str, kind: &str, title: &str, hour: u32) -> Value {
    json!({"id": id, "at": format!("2026-10-16T{hour:02}:00"), "kind": kind, "title": title,
        "source": "evidence", "origin": "user"})
}

fn results(home: &Path, rows: &[Value]) {
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    put(home, "day/2026-10-16.jsonl", &text);
}

/// The production day build of a Friday afternoon, as the web app gets it.
fn day_build(home: &Path) -> Value {
    let text = ok(home, "2026-10-16T16:00:00", &["__web-daylog"]);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// 42 work rows in 6 groups, a meeting pair, and three tasks.
fn busy_day() -> tempfile::TempDir {
    let temp = home();
    let home = temp.path();
    let mut rows = Vec::new();
    for (repo, count) in [("agentbrew", 6), ("dotfiles", 5), ("minsky", 4)] {
        for n in 1..=count {
            rows.push(row(
                &format!("pr:example-org/{repo}#{n}"),
                "pr",
                &format!("feat: {repo} step {n} (#{n})"),
                11,
            ));
        }
    }
    rows.push(row(
        "pr:acme/billing#7",
        "pr",
        "Backfill old invoices for PROJ-55 (#7)",
        11,
    ));
    rows.push(row("jira:PROJ-57", "jira", "PROJ-57: Close the ledger", 11));
    for n in 1..=25 {
        rows.push(row(
            &format!("git:careerbrew:{n:012x}"),
            "commit",
            &format!("fix: careerbrew commit number {n}"),
            11,
        ));
    }
    rows.push(row(
        "pr:acme/docs#2",
        "pr",
        "docs: fix the typo in setup (#2)",
        11,
    ));
    rows.push(row("pr:someone/website#3", "pr", "Fix the footer (#3)", 11));
    rows.push(row("meeting:1", "meeting", "Billing sync", 10));
    rows.push(row("meeting:2", "meeting", "1:1 with my manager", 14));
    results(home, &rows);
    put(
        home,
        "work/tasks.yaml",
        "tasks:
- {id: t001, title: PROJ-60 Write the queue design doc, status: open, impact: 3, urgency: 3, estimate_h: 1}
- {id: t002, title: Ship the export, status: open, impact: 4, urgency: 4, estimate_h: 1, due: '2026-10-14', links: ['https://github.com/example-org/agentbrew/issues/3']}
- {id: t003, title: Update the setup guide, status: open, impact: 2, urgency: 2, estimate_h: 1}
",
    );
    settings(home, PRIORITY);
    temp
}

#[test]
fn the_built_update_has_no_ids_and_only_checkable_numbers() {
    let temp = busy_day();
    let build = day_build(temp.path());
    let body = build["pm"]["body"].as_str().unwrap();
    let labels: Vec<&str> = body
        .lines()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            "billing",
            "tooling",
            "careerbrew",
            "docs",
            "website",
            "Other"
        ],
        "{body}"
    );
    let ids = Regex::new(r"\bt\d{3}\b|\b[A-Z][A-Z0-9]+-\d+\b|#\d+").unwrap();
    assert!(!ids.is_match(body), "{body}");
    let prefix = Regex::new(r"\b(?:feat|fix|docs)(?:\([^)]*\))?:").unwrap();
    for line in body.lines() {
        let after = line.split_once(": ").unwrap().1;
        assert!(!prefix.is_match(after), "{body}");
    }
    let date = Regex::new(r"\d{4}-\d{2}-\d{2}").unwrap();
    let dates: Vec<&str> = date.find_iter(body).map(|found| found.as_str()).collect();
    assert_eq!(dates, ["2026-10-14"], "{body}");
    let allowed: BTreeSet<String> = (1..=25).map(|n| n.to_string()).collect();
    let rest = date.replace_all(body, "");
    for number in Regex::new(r"\d+").unwrap().find_iter(&rest) {
        assert!(
            allowed.contains(number.as_str()),
            "{}: {body}",
            number.as_str()
        );
    }
    for word in ["score", "impact", "priority"] {
        assert!(!body.contains(word), "{word}: {body}");
    }
}

#[test]
fn built_done_rows_name_their_priority_project_and_repo() {
    let temp = busy_day();
    let build = day_build(temp.path());
    let shipped = build["log"]["details"]["done"]["Shipped"]
        .as_array()
        .unwrap_or_else(|| panic!("{build}"));
    let find = |title: &str| {
        shipped
            .iter()
            .find(|row| row["title"] == title)
            .unwrap_or_else(|| panic!("{title}: {shipped:?}"))
    };
    let dotfiles = find("feat: dotfiles step 2 (#2)");
    assert_eq!(dotfiles["project"], "tooling");
    assert_eq!(dotfiles["repo"], "example-org/dotfiles");
    assert_eq!(find("PROJ-57: Close the ledger")["project"], "billing");
}

#[test]
fn utf_8_and_iso_8601_stay_in_the_built_update() {
    let temp = home();
    results(
        temp.path(),
        &[
            row(
                "git:shop:aaa111",
                "commit",
                "fix: decode UTF-8 file names",
                11,
            ),
            row(
                "pr:acme/billing#8",
                "pr",
                "Parse ISO-8601 dates for PROJ-56 (#8)",
                11,
            ),
            row("gdocs:1", "gdocs", "UTF-8 migration plan", 11),
        ],
    );
    settings(temp.path(), PRIORITY);
    let build = day_build(temp.path());
    let body = build["pm"]["body"].as_str().unwrap();
    assert_eq!(
        body.lines().collect::<Vec<_>>(),
        [
            "billing: parse ISO-8601 dates (1 PR).",
            "shop: decode UTF-8 file names (1 commit).",
            "Other: UTF-8 migration plan (1 doc)."
        ]
    );
}

/// The saved `project_priority` list items.
fn saved_priority(home: &Path) -> Vec<String> {
    read(home, "settings.yaml")
        .lines()
        .skip_while(|line| !line.starts_with("project_priority:"))
        .skip(1)
        .map_while(|line| line.trim_start().strip_prefix("- "))
        .map(|value| value.trim_matches('\'').to_owned())
        .collect()
}

const NOW: &str = "2026-10-16T10:00:00";

#[test]
fn the_priority_setting_validates_and_round_trips() {
    let temp = home();
    let home = temp.path();
    let set = |value: &str| run(home, NOW, &["config", "set", "project_priority", value]);
    let want = ["billing=PROJ-*|acme/billing", "tooling"];
    for value in [
        "billing=PROJ-*|acme/billing, tooling",
        "billing=PROJ-*|acme/billing,tooling",
    ] {
        let (code, out, err) = set(value);
        assert_eq!(code, Some(0), "{value}: {out}{err}");
        assert_eq!(
            saved_priority(home),
            want,
            "{}",
            read(home, "settings.yaml")
        );
    }
    let before = read(home, "settings.yaml");
    for (bad, why) in [
        ("Billing=x", "lowercase"),
        ("a=x, a=y", "twice"),
        ("a=", "no pattern"),
        ("a=x y", "pattern"),
    ] {
        let (code, out, err) = set(bad);
        assert_eq!(code, Some(2), "{bad}: {out}{err}");
        assert!(format!("{out}{err}").contains(why), "{bad}: {out}{err}");
        assert_eq!(read(home, "settings.yaml"), before, "{bad}");
    }
    let (code, out, err) = set("");
    assert_eq!(code, Some(0), "{out}{err}");
    let saved = read(home, "settings.yaml");
    assert!(saved.contains("project_priority: []"), "{saved}");
}

#[test]
fn the_priority_commands_edit_one_project_at_a_time() {
    let temp = home();
    let home = temp.path();
    let priority = |args: &[&str]| {
        let all = [&["work", "priority"], args].concat();
        run(home, NOW, &all)
    };
    let done = |args: &[&str]| {
        let (code, out, err) = priority(args);
        assert_eq!(code, Some(0), "{args:?}: {out}{err}");
        out
    };
    assert!(done(&["show"]).contains("no project priority yet"));
    done(&[
        "set",
        "billing",
        "--match",
        "PROJ-*",
        "--match",
        "acme/billing",
    ]);
    done(&["set", "tooling", "--match", "*/agentbrew"]);
    done(&["set", "tooling", "--rank", "1"]);
    assert_eq!(
        saved_priority(home),
        ["tooling=*/agentbrew", "billing=PROJ-*|acme/billing"]
    );
    // An owner's task: one an agent adds waits for the owner's accept.
    put(
        home,
        "work/tasks.yaml",
        "tasks:\n- id: t001\n  title: PROJ-9 Add retries\n  impact: 3\n  urgency: 3\n  estimate_h: 1\n",
    );
    let shown = done(&["show"]);
    for part in ["1. tooling", "2. billing", "1 open task"] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    done(&["remove", "tooling"]);
    assert_eq!(saved_priority(home), ["billing=PROJ-*|acme/billing"]);
    for args in [&["remove", "nope"][..], &["set", "x", "--rank", "0"][..]] {
        let (code, out, err) = priority(args);
        assert_eq!(code, Some(2), "{args:?}: {out}{err}");
    }
    assert_eq!(saved_priority(home), ["billing=PROJ-*|acme/billing"]);
}

/// The only test here that sets this process's environment.
#[test]
fn the_plan_next_step_and_dashboard_follow_the_project_priority() {
    let temp = home();
    let home = temp.path();
    put(
        home,
        "work/tasks.yaml",
        "tasks:
- {id: t001, title: PROJ-61 Add retries, status: open, impact: 3, urgency: 3, estimate_h: 1}
- {id: t002, title: Polish the sync output, status: open, impact: 3, urgency: 3, estimate_h: 1, links: ['https://github.com/example-org/agentbrew/issues/9']}
",
    );
    settings(home, "tooling=*/agentbrew, billing=PROJ-*");

    let plan = ok(home, NOW, &["day", "plan"]);
    let scheduled: Vec<&str> = Regex::new(r"(?m)^  \d\d:\d\d-\d\d:\d\d  (t\d+)  ")
        .unwrap()
        .captures_iter(&plan)
        .map(|found| found.get(1).unwrap().as_str())
        .collect();
    assert_eq!(scheduled, ["t002", "t001"], "{plan}");
    let next = ok(home, NOW, &["day", "next"]);
    let first = next
        .lines()
        .find(|line| line.starts_with("next: "))
        .unwrap_or_else(|| panic!("{next}"));
    assert!(first.contains("t002") && !first.contains("t001"), "{next}");
    assert!(next.contains("project tooling (priority 1 of 2)"), "{next}");

    std::env::set_var("HOME", home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.join("data")),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("DO_NOT_TRACK", "1");
    let day = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    let rank = || priorities::rank_with(&home.join("data"), day, &|_, _| 0.0).unwrap();
    let ranked = rank();
    let ids: Vec<&str> = ranked.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["t002", "t001"]);
    assert_eq!(ranked[0]["parts"]["project"], "tooling");
    let bonus = |at: usize| ranked[at]["parts"]["project_bonus"].as_f64().unwrap();
    assert!(bonus(0) > bonus(1) && bonus(1) > 0.0, "{ranked:?}");

    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        repo().join("web/dist"),
    );
    let request = Request {
        method: "GET".into(),
        target: "/api/focus/now".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(reply) = state.handle(&request, b"") else {
        panic!("focus handed over");
    };
    let text = String::from_utf8(reply.body).unwrap();
    assert_eq!(reply.status, 200, "{text}");
    let now: Value = serde_json::from_str(&text).unwrap();
    let why = now["horizon"]["items"][0]["why"]
        .as_str()
        .unwrap_or_default();
    assert!(
        why.contains("project bonus 3 for tooling (priority 1 of 2)"),
        "{text}"
    );

    settings(home, "billing=PROJ-*, tooling=*/agentbrew");
    let turned = rank();
    let ids: Vec<&str> = turned.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["t001", "t002"]);
}

#[test]
fn ticket_keys_and_ticket_projects_come_from_the_named_patterns() {
    let entries = |setting: &str| project_priority::entries_from(&json!(setting));
    let text = "fix: decode UTF-8 names in PROJ-12";
    let keys =
        |setting: &str, link: &str| project_priority::keys(text, "", link, "", &entries(setting));
    let has = |keys: &[String], want: &str| keys.iter().any(|key| key == want);
    let generic = keys("", "");
    assert!(
        has(&generic, "proj") && !has(&generic, "utf"),
        "{generic:?}"
    );
    let ticket = careerbrew_day::pm_text::Ticket::new(&[], &[]);
    assert_eq!(
        careerbrew_day::pm_text::plain("Parse ISO-8601 dates", 70, &ticket),
        "parse ISO-8601 dates"
    );
    let named = keys("billing=OPS-*", "");
    assert!(!has(&named, "proj"), "{named:?}");
    let linked = keys("billing=OPS-*", "https://jira.example.com/browse/PROJ-12");
    assert!(has(&linked, "proj"), "{linked:?}");

    for setting in [
        "platform=api-*|*/platform",
        "web-2",
        "sre=SRE",
        "billing=*billing*",
    ] {
        let found = project_priority::ticket_projects(&entries(setting));
        assert!(found.is_empty(), "{setting}: {found:?}");
    }
    let both = project_priority::ticket_projects(&entries("billing=PROJ, ops=OPS-*|api-*"));
    assert_eq!(both, BTreeSet::from(["OPS".to_owned(), "PROJ".to_owned()]));
}
