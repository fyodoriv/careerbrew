//! `day log` and `GET /api/daylog` without Python against what the pinned Python prints, writes and
//! logs for the same synthetic home (#1368). Record `fixtures/day_log.json`
//! again with the hosted `oracle-drivers` recording.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// The case's home under `base`; its data files are sealed for a sealed case.
fn home_of(case: &Value, base: &Path) -> (PathBuf, Option<String>) {
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let key = case["sealed"].as_bool().unwrap_or(false).then(|| {
        careerbrew_vault::synthetic::key_for_data(&root, &base.join("backup.key"), true).unwrap()
    });
    for (name, body) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = match &key {
            Some(key) => careerbrew_vault::seal(key, str_of(body).as_bytes()).unwrap(),
            None => str_of(body).as_bytes().to_vec(),
        };
        std::fs::write(path, bytes).unwrap();
    }
    if let Some(ics) = case["ics"].as_str() {
        std::fs::write(base.join("cal.ics"), ics).unwrap();
    }
    (root, key)
}

/// A data file as text; None when it is missing.
fn stored(root: &Path, key: Option<&str>, name: &str) -> Option<String> {
    let bytes = std::fs::read(root.join(name)).ok()?;
    let plain = match key {
        Some(key) => careerbrew_vault::open(Some(key), &bytes).unwrap(),
        None => bytes,
    };
    Some(String::from_utf8(plain).unwrap())
}

/// The planner and day log rows, without clock fields.
fn events(root: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| ["day.log", "day.plan", "calendar.error"].contains(&str_of(&row["event"])))
        .map(|row| {
            let kept = ["event", "status", "items", "tasks", "meetings"]
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect::<serde_json::Map<_, _>>();
            Value::Object(kept)
        })
        .collect()
}

/// The binary on one home, with a cleared environment and a pinned clock.
fn native(root: &Path, base: &Path, now: &str, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", base)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_NOW", now)
        .env("CAREERBREW_EVENTS", "on")
        .env("DO_NOT_TRACK", "1");
    command
}

#[test]
fn day_log_is_native_and_matches_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_log.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut failed = Vec::new();
    for case in cases {
        let name = str_of(&case["name"]);
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (root, key) = home_of(case, &base);
        let mut command = native(&root, &base, str_of(&case["now"]), &["day", "log"]);
        // The recorded files are plain; only the sealed case keeps its key.
        if key.is_none() {
            command.env("CAREERBREW_ENCRYPT", "off");
        }
        let out = command.output().unwrap();
        let today = &str_of(&case["now"])[..10];
        let key = key.as_deref();
        let plan = stored(&root, key, &format!("day/plan-{today}.json"))
            .map(|text| serde_json::from_str::<Value>(&text).unwrap());
        let got = json!({
            "code": out.status.code(),
            "stdout": String::from_utf8_lossy(&out.stdout),
            "log": stored(&root, key, &format!("day/log-{today}.md")),
            "plan": plan,
            "events": events(&root),
        });
        let want = json!({
            "code": 0,
            "stdout": case["stdout"],
            "log": case["log"],
            "plan": case["plan"],
            "events": case["events"],
        });
        if got != want {
            failed.push(format!(
                "{name}\n got: {got}\nwant: {want}\nerr: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// `updated_at` is the real clock of the write on both sides.
fn without_clock(body: &str) -> String {
    let mark = "\"updated_at\": \"";
    let mut parts = body.split(mark);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = part.find('"').map_or("", |end| &part[end..]);
        out = out + mark + rest;
    }
    out
}

#[test]
fn api_daylog_is_native_and_matches_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_log.json")).unwrap();
    let mut failed = Vec::new();
    let team: Value = serde_json::from_str(include_str!("fixtures/web_team_daylog.json")).unwrap();
    let plugin: Value =
        serde_json::from_str(include_str!("fixtures/web_plugin_daylog.json")).unwrap();
    let promotion: Value =
        serde_json::from_str(include_str!("fixtures/web_promotion_daylog.json")).unwrap();
    let outlook: Value =
        serde_json::from_str(include_str!("fixtures/web_outlook_daylog.json")).unwrap();
    let mixed: Value =
        serde_json::from_str(include_str!("fixtures/web_daylog_mixed_home.json")).unwrap();
    assert!(promotion["saved"]["day/log-2026-11-20.md"].is_string());
    assert!(promotion["saved"]["day/pm-shown-2026-11-20.json"].is_string());
    for case in record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .chain([&team, &plugin, &promotion, &outlook, &mixed])
    {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (root, key) = home_of(case, &base);
        let mut command = native(&root, &base, str_of(&case["now"]), &["__web-daylog"]);
        if let Some(replies) = case["http"].as_object() {
            let http = base.join("http");
            for (name, reply) in replies {
                let path = http.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, reply.to_string()).unwrap();
            }
            command
                .env("SYNTHETIC_OUTLOOK", "synthetic")
                .env("CAREERBREW_HTTP_FIXTURES", http);
        }
        let out = command.output().unwrap();
        if case.get("http").is_some() || case["web_effects"] == true {
            assert_eq!(json!(events(&root)), case["events"]);
            let today = &str_of(&case["now"])[..10];
            let plan = stored(&root, key.as_deref(), &format!("day/plan-{today}.json"))
                .map(|text| serde_json::from_str::<Value>(&text).unwrap());
            // #816: the synthetic release earns delivery.
            let expected = case["plan"]
                .to_string()
                .replace("closes promotion gap ;", "closes promotion gap delivery;");
            assert_eq!(
                json!(plan),
                serde_json::from_str::<Value>(&expected).unwrap()
            );
        }
        let got = without_clock(&String::from_utf8_lossy(&out.stdout));
        let want = without_clock(str_of(&case["view"]));
        if !out.status.success() || got != want {
            failed.push(format!(
                "{} ({:?})\n got: {got}\nwant: {want}",
                str_of(&case["name"]),
                out.status.code()
            ));
        }
        if let Some(files) = case["saved"].as_object() {
            for (name, expected) in files {
                let actual = stored(&root, key.as_deref(), name);
                if actual.as_deref() != expected.as_str() {
                    failed.push(format!(
                        "{}: {name}\n got: {actual:?}\nwant: {expected}",
                        str_of(&case["name"])
                    ));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// A refusal raised inside the save's `check()`, after the home check and the
/// planner: the PM edit history is a folder, which only the draft finds out.
/// Reading may leave empty lock files, which hold no data.
#[test]
fn a_refusal_inside_the_check_writes_no_data() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = json!({ "settings.yaml": "timezone: America/New_York\n" });
    let (root, _) = home_of(&json!({ "files": files }), &base);
    std::fs::create_dir_all(root.join("day/pm-edits.jsonl")).unwrap();
    let before = data_of(&root);
    let out = native(&root, &base, "2026-11-05T09:30:00", &["__web-daylog"])
        .env("CAREERBREW_ENCRYPT", "off")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
    assert!(out.stdout.is_empty());
    assert_eq!(data_of(&root), before);
}

/// The Send button is on when Slack is a source of the owner, or connected
/// with `careerbrew connect slack`, as in Python's `_slack_source()`.
#[test]
fn the_draft_knows_a_slack_source_of_the_owner() {
    let slack = "- {kind: slack, token: 'op://synthetic/update/slack'}\n";
    let jira = "- {kind: jira, token: 'env:SYNTHETIC_JIRA'}\n";
    let email = "timezone: America/New_York\npm_send_via: email\n";
    let plain = "timezone: America/New_York\npm_slack: '#synthetic-pm'\n";
    // (settings, file, text, wanted `slack_configured`)
    let cases = [
        (
            plain,
            "work/connectors.yaml",
            format!("connectors:\n{slack}"),
            true,
        ),
        (
            plain,
            "work/sources.yaml",
            format!("sources:\n{slack}"),
            true,
        ),
        (
            plain,
            "work/connectors.yaml",
            format!("connectors:\n{jira}"),
            false,
        ),
        (
            email,
            "work/connectors.yaml",
            format!("connectors:\n{slack}"),
            false,
        ),
    ];
    for (settings, file, text, wanted) in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let mut files = serde_json::Map::new();
        files.insert("settings.yaml".into(), json!(settings));
        files.insert(file.into(), json!(text));
        let (root, _) = home_of(&json!({ "files": files }), &base);
        use std::os::unix::fs::PermissionsExt;
        let marker = base.join("secret-read");
        let tool = base.join("op");
        std::fs::write(&tool, "#!/bin/sh\n: > \"$HOME/secret-read\"\nexit 1\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
        let out = native(&root, &base, "2026-11-05T09:30:00", &["__web-daylog"])
            .env("PATH", format!("{}:/usr/bin:/bin", base.display()))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{file} {text}: {out:?}");
        assert!(!marker.exists(), "building the PM view read a credential");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("op://synthetic"));
        let view: Value = serde_json::from_slice(&out.stdout).unwrap();
        if settings == plain {
            assert_eq!(view["pm"]["to"], "#synthetic-pm");
        }
        assert_eq!(
            view["pm"]["slack_configured"],
            json!(wanted),
            "{file} {text}"
        );
    }
}

/// Records of other features do not make the web day log hand over (#1952).
#[test]
fn records_the_day_log_never_reads_do_not_hand_it_over() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = json!({
        "settings.yaml": "timezone: America/New_York\n",
        "career-ops/reports/001-sample.md": "sample\n",
        "jobs/notion-board.json": "{}",
        "library/notion/index.json": "{}",
        "out/standup.html": "<p>sample</p>",
        "prep/sample.json": "{}",
        "review.jsonl": "{}\n",
        "tutor/decks/sample.yaml": "cards: []\n",
        "work/standup-notes.json": "{}",
        "work/standup.json": "{}",
    });
    let (root, _) = home_of(&json!({ "files": files }), &base);
    let out = native(&root, &base, "2026-11-05T09:30:00", &["__web-daylog"])
        .env("CAREERBREW_ENCRYPT", "off")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stored(&root, None, "day/log-2026-11-05.md").is_some());
}

#[test]
fn the_web_child_exits_one_when_the_draft_saves_but_the_log_cannot() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = json!({"settings.yaml": "timezone: America/New_York\n"});
    let (root, _) = home_of(&json!({"files": files}), &base);
    let log = root.join("day/log-2026-11-05.md");
    std::fs::create_dir_all(&log).unwrap();

    let out = native(&root, &base, "2026-11-05T09:30:00", &["__web-daylog"])
        .env("CAREERBREW_ENCRYPT", "off")
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty());
    let draft = stored(&root, None, "day/pm-shown-2026-11-05.json").expect("saved PM draft");
    let draft: Value = serde_json::from_str(&draft).unwrap();
    assert!(draft["shown"].is_string());
    assert!(log.is_dir());
    assert!(!events(&root).iter().any(|row| row["event"] == "day.log"));
}

/// Every file under `root` with data: no folder and no empty lock file.
fn data_of(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = folder(root);
    out.retain(|(path, bytes)| {
        !path.is_dir() && !(bytes.is_empty() && path.to_string_lossy().ends_with(".lock"))
    });
    out
}

/// Every file under `root` with its bytes.
fn folder(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.push((path.clone(), Vec::new()));
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.push((path, bytes));
            }
        }
    }
    out.sort();
    out
}

/// A second read of the web day log writes nothing that the change poll sees.
#[test]
fn a_repeated_api_daylog_read_rewrites_no_file() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_log.json")).unwrap();
    let case = &record["cases"][0];
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (root, _) = home_of(case, &base);
    let read = || {
        let out = native(&root, &base, str_of(&case["now"]), &["__web-daylog"])
            .output()
            .unwrap();
        assert!(out.status.success());
        data_of(&root)
            .into_iter()
            .map(|(path, _)| {
                let written = std::fs::metadata(&path).unwrap().modified().unwrap();
                (path, written)
            })
            .filter(|(path, _)| !path.starts_with(root.join("logs")))
            .collect::<Vec<_>>()
    };
    let first = read();
    assert_eq!(read(), first);
}

#[test]
fn housekeeping_keeps_the_first_five_unread_notes_in_file_order() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = json!({
        ".plaintext": "",
        "settings.yaml": "timezone: Etc/UTC\n",
        "work/tasks.yaml": r#"tasks:
- {id: t001, title: Ship the export, due: "2026-10-14", impact: 4, urgency: 4, estimate_h: 1, competencies: [impact]}
- {id: t002, title: Write the queue doc, due: "2026-10-19", impact: 3, urgency: 3, estimate_h: 1, competencies: [design]}
"#,
        "work/projects.yaml": r#"projects:
  billing:
    sources:
    - {kind: memory, ref: ignored.md, reference: true}
    - {kind: memory, ref: notes/billing.md}
  old:
    archived_at: "2026-10-09"
    sources: [{kind: memory, ref: archive.md}]
  alpha:
    sources:
    - {kind: memory, ref: z.md}
    - {kind: memory, ref: y.md}
    - {kind: memory, ref: x.md}
    - {kind: memory, ref: w.md}
    - {kind: memory, ref: v.md}
"#,
    });
    let (root, _) = home_of(&json!({"files": files}), &base);
    let out = native(&root, &base, "2026-10-16T16:00:00", &["__web-daylog"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let view: Value = serde_json::from_slice(&out.stdout).unwrap();
    let log = &view["log"];
    assert_eq!(
        log["blockers"],
        json!(["t001 Ship the export is overdue (due 2026-10-14)"])
    );
    assert_eq!(
        log["risks"],
        json!(["t002 Write the queue doc is due 2026-10-19"])
    );
    assert_eq!(
        log["housekeeping"],
        json!([
            "billing: memory notes/billing.md not read for ever",
            "alpha: memory z.md not read for ever",
            "alpha: memory y.md not read for ever",
            "alpha: memory x.md not read for ever",
            "alpha: memory w.md not read for ever",
        ])
    );
    let md = str_of(&view["markdown"]);
    assert!(md.contains("## Blockers\n") && md.contains("## Risks\n"));
    assert!(!md.contains("Blockers and risks"));
    assert!(md.find("billing: memory").unwrap() > md.find("## Housekeeping\n").unwrap());
    let pm = str_of(&view["pm"]["body"]);
    assert!(pm.contains("overdue: ship the export (due 2026-10-14)"));
    assert!(!pm.contains("not read"));
}

#[test]
fn prep_gates_stay_out_of_the_plan_for_tomorrow_and_the_pm_update() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    // More work than one day holds, so tomorrow's plan has tasks of its own.
    let tasks = (1..=10)
        .map(|n| format!("- {{id: t{n:03}, title: Ship part {n}, impact: 4, estimate_h: 3}}\n"))
        .collect::<String>();
    let files = json!({
        ".plaintext": "",
        "settings.yaml": "timezone: Etc/UTC\n",
        "work/tasks.yaml": format!("tasks:\n{tasks}"),
        "work/projects.yaml": "projects:\n  demo: {kind: prep, event_on: '2026-11-03T16:00', sources: []}\n",
    });
    let (root, key) = home_of(&json!({"files": files}), &base);
    let now = "2026-11-02T09:00:00";
    // Tomorrow's plan holds the gates, so the log has rows to leave out.
    let out = native(&root, &base, now, &["day", "plan", "--date", "2026-11-03"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let tomorrow = stored(&root, key.as_deref(), "day/plan-2026-11-03.json").unwrap();
    assert!(tomorrow.contains("gate:demo:"), "{tomorrow}");
    let out = native(&root, &base, now, &["__web-daylog"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let view: Value = serde_json::from_slice(&out.stdout).unwrap();
    let planned = view["log"]["planned"].to_string();
    assert!(planned.contains("Ship part"), "{planned}");
    assert!(!planned.contains("Prep gate"), "{planned}");
    let details = view["log"]["details"]["planned"].to_string();
    assert!(details.contains("Ship part"), "{details}");
    assert!(!details.contains("Prep gate"), "{details}");
    let pm = view["pm"].to_string();
    let pm = pm.to_lowercase();
    assert!(pm.contains("ship part"), "{pm}");
    assert!(!pm.contains("prep gate"), "{pm}");
}

#[test]
fn housekeeping_filters_before_rounding_and_preserves_ties() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = json!({
        ".plaintext": "",
        "settings.yaml": "timezone: Etc/UTC\n",
        "work/projects.yaml": r#"projects:
  beta:
    stale_after_days: 2
    sources:
    - {kind: memory, ref: exact.md, checked_at: "2026-10-14T12:00:00-04:00"}
    - {kind: memory, ref: almost.md, checked_at: "2026-10-14T11:59:59-04:00"}
    - {kind: memory, ref: tie.md, checked_at: "2026-10-08T16:00:00Z"}
  alpha:
    sources:
    - {kind: memory, ref: fresh.md, checked_at: "2026-10-10T16:00:00Z"}
    - {kind: memory, ref: older.md, checked_at: "2026-10-08T15:59:00Z"}
    - {kind: memory, ref: oldest.md, checked_at: "2026-10-07T04:00:00Z"}
    - {kind: memory, ref: never.md}
"#,
    });
    let (root, _) = home_of(&json!({"files": files}), &base);
    let out = native(&root, &base, "2026-10-16T16:00:00", &["__web-daylog"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let view: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        view["log"]["housekeeping"],
        json!([
            "alpha: memory never.md not read for ever",
            "alpha: memory oldest.md not read for 9.5 days",
            "beta: memory tie.md not read for 8.0 days",
            "alpha: memory older.md not read for 8.0 days",
            "beta: memory almost.md not read for 2.0 days",
        ])
    );
}

/// A url note on a home with no plugin has no reader here or in Python's
/// housekeeping, so the log is written without it (#1995).
#[test]
fn a_remote_source_does_not_hand_the_log_over() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = json!({
        "settings.yaml": "timezone: America/New_York\n",
        "work/projects.yaml": "projects:\n  alpha:\n    sources:\n    - {kind: url, ref: 'https://example.invalid/alpha-doc'}\n    - {kind: memory, ref: 'https://example.invalid/note'}\n",
    });
    let (root, _) = home_of(&json!({ "files": files }), &base);
    let out = native(&root, &base, "2026-11-05T09:30:00", &["day", "log"])
        .env("CAREERBREW_ENCRYPT", "off")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stored(&root, None, "day/log-2026-11-05.md").is_some());
}

#[test]
fn a_refused_day_log_changes_nothing() {
    let settings = "timezone: America/New_York\n";
    let pinned = "2026-11-05T09:30:00";
    // (case, data file, text, clock, exit code)
    let cases = [
        (
            // Python stops here too: `'str' object has no attribute 'get'`.
            "a source that is text, not a mapping",
            "work/projects.yaml",
            "projects:\n  alpha:\n    sources:\n    - slack:C1\n",
            pinned,
            1,
        ),
        (
            "a checked note needs an offset",
            "work/projects.yaml",
            "projects:\n  alpha:\n    sources:\n    - {kind: memory, ref: a.md, checked_at: '2026-09-01T12:00:00'}\n",
            pinned,
            64,
        ),
        (
            "a row only Python can read",
            "work/feed/events.jsonl",
            "{\"id\": 5, \"personal\": true}\n",
            pinned,
            64,
        ),
        (
            "a pin with an offset",
            "settings.yaml",
            settings,
            "2026-11-05T23:30:00-08:00",
            64,
        ),
    ];
    for (name, file, text, now, exit) in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let mut files = serde_json::Map::new();
        files.insert("settings.yaml".into(), json!(settings));
        files.insert(file.into(), json!(text));
        let (root, _) = home_of(&json!({ "files": files }), &base);
        let before = folder(&root);
        let out = native(&root, &base, now, &["day", "log"]).output().unwrap();
        assert_eq!(out.status.code(), Some(exit), "{name}");
        let mut after = folder(&root);
        if exit == 1 {
            // An answer writes its event row and nothing else.
            after.retain(|(path, _)| !path.starts_with(root.join("logs")));
            let answer = String::from_utf8_lossy(&out.stdout);
            assert!(
                answer.contains("cannot read work/projects.yaml"),
                "{answer}"
            );
        }
        assert_eq!(after, before, "{name}");
    }
}

/// A linked `work` or `day` folder inside the data folder reads as a folder
/// does (#2902).
#[test]
fn api_daylog_reads_a_linked_work_or_day_folder() {
    let settings = "timezone: America/New_York\n";
    for (link, kept, file) in [
        ("work", "kept-work", "kept-work/tasks.yaml"),
        ("day", "kept-day", "kept-day/pm-edits.jsonl"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let mut files = serde_json::Map::new();
        files.insert("settings.yaml".into(), json!(settings));
        files.insert(file.into(), json!(""));
        let (root, _) = home_of(&json!({ "files": files }), &base);
        std::os::unix::fs::symlink(kept, root.join(link)).unwrap();
        let out = native(&root, &base, "2026-11-05T09:30:00", &["__web-daylog"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{link}");
        assert!(!out.stdout.is_empty(), "{link}");
    }
}

/// A refused `GET /api/daylog` hands over before the first write: the front
/// then asks Python, which would log every event again.
#[test]
fn a_refused_api_daylog_changes_nothing() {
    let settings = "timezone: America/New_York\n";
    let lock = r#"{"plugins":{"sample":{"version":"1"}}}"#;
    // (case, data files, sealed with the key then removed)
    type Refusal<'a> = (&'a str, &'a [(&'a str, &'a str)], bool);
    let cases: [Refusal; 3] = [
        (
            "a plugin without team settings",
            &[
                ("plugins.lock.json", lock),
                ("plugins/sample/plugin.yaml", "name: sample\n"),
            ],
            false,
        ),
        (
            "PM edits that cannot be read",
            &[("day/pm-edits.jsonl", "{\"day\": 1\n")],
            false,
        ),
        (
            "sealed files with no key",
            &[("work/tasks.yaml", "tasks: []\n")],
            true,
        ),
    ];
    for (name, extra, sealed) in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let mut files = serde_json::Map::new();
        files.insert("settings.yaml".into(), json!(settings));
        for (file, text) in extra {
            files.insert((*file).into(), json!(text));
        }
        let (root, _) = home_of(&json!({ "files": files, "sealed": sealed }), &base);
        if sealed {
            std::fs::remove_file(base.join("backup.key")).unwrap();
        }
        let before = folder(&root);
        let out = native(&root, &base, "2026-11-05T09:30:00", &["__web-daylog"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{name}");
        assert!(out.stdout.is_empty(), "{name}");
        assert_eq!(folder(&root), before, "{name}");
    }
}
