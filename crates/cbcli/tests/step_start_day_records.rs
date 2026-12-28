//! `careerbrew start` and `day watch once` in a home that holds records of
//! daily work (#2456): sessions, loops, the team, growth days, the machine
//! record and the day's work files. Python answers are recorded on Linux.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;
#[allow(dead_code)]
#[path = "common/sealed_day.rs"]
mod sealed_day;

use common::*;
use refresh::*;

type Files = &'static [(&'static str, &'static str)];

const NOW: &str = "2026-11-30T09:00:00";
const START: &[&str] = &["start", "--no-watch", "--no-web"];
const ONCE: &[&str] = &["day", "watch", "once"];

const PLAIN: (&str, &str) = (".plaintext", "");
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the sample export\n  status: open\n  estimate_h: 2\n  source: user\n",
);
const SESSIONS: (&str, &str) = (
    "work/sessions.json",
    r#"{"claims": [], "quiet_receipts": {}, "sessions": [{"day": "2026-11-30", "ended": "", "handoff": "", "handoff_id": "", "handoff_link": "", "id": "s1", "opening_brief": "", "project": "sample", "project_incarnation": "5048be67aa304a69a1fbb8d3021f92c1", "record_id": "969695527a1d442fbe78fd12c602be3b", "started": "2026-11-30T08:00:00+00:00"}]}"#,
);
const LOOPS: (&str, &str) = (
    "day/loops.json",
    r#"{"inputs": {}, "loops": [{"day": "2026-11-30", "id": "c1", "kind": "cron", "started": "2026-11-30T08:00+00:00", "step": "", "stopped": ""}], "passes": []}"#,
);
const TEAM: (&str, &str) = ("work/team.yaml", "team:\n- name: sample-mate\n");
const GROWTH: (&str, &str) = (
    "growth/days.jsonl",
    "{\"day\": \"2026-11-30\", \"ai_h\": 1.0, \"hours\": 2.0, \"target\": 0.2}\n",
);
const MACHINE: (&str, &str) = ("machine.yaml", "role: personal\nlabel: personal\n");
const WORK_TODAY: (&str, &str) = (
    "day/work-2026-11-30.json",
    r#"{"day": "2026-11-30", "handled": {}, "rows": [{"at": "2026-11-30T08:30:00+00:00", "attempt": 0, "ended": "2026-11-30T08:30:00+00:00", "error_class": "", "link": "", "needs_you": "", "next": "", "retry": false, "seconds": null, "started": "", "status": "done", "step": "/sample-step", "summary": "sample", "timed_out": false, "verify": ""}]}"#,
);
const HISTORY: (&str, &str) = (
    "day/work-history.json",
    r#"{"days": {"2026-11-30": {"/sample-step": {"seconds": null, "status": "done"}}}}"#,
);

const GROWTH_TWO: (&str, &str) = (
    "growth/days.jsonl",
    "{\"day\": \"2026-11-29\", \"ai_h\": 0.5, \"hours\": 3.0, \"target\": 0.2}\n{\"day\": \"2026-11-30\", \"ai_h\": 1.0, \"hours\": 2.0, \"target\": 0.2}\n",
);
const WORK_BEFORE: (&str, &str) = (
    "day/work-2026-11-29.json",
    r#"{"day": "2026-11-29", "handled": {}, "rows": [{"at": "2026-11-29T10:00:00+00:00", "attempt": 0, "ended": "2026-11-29T10:00:00+00:00", "error_class": "", "link": "", "needs_you": "Answer the sample question", "next": "", "retry": false, "seconds": null, "started": "", "status": "needs_you", "step": "/sample-step", "summary": "sample", "timed_out": false, "verify": ""}]}"#,
);
const HISTORY_TWO: (&str, &str) = (
    "day/work-history.json",
    r#"{"days": {"2026-11-29": {"/sample-step": {"seconds": null, "status": "needs_you"}}, "2026-11-30": {"/sample-step": {"seconds": null, "status": "done"}}}}"#,
);
const PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  sample:\n    incarnation_id: 5048be67aa304a69a1fbb8d3021f92c1\n    created_at: '2026-11-29T15:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n",
);

/// One day of every record.
const ONE_DAY: Files = &[
    PLAIN, TASKS, SESSIONS, LOOPS, TEAM, GROWTH, MACHINE, WORK_TODAY, HISTORY,
];
/// Two days of records, with a project.
const TWO_DAYS: Files = &[
    PLAIN,
    TASKS,
    PROJECTS,
    SESSIONS,
    LOOPS,
    TEAM,
    GROWTH_TWO,
    MACHINE,
    WORK_BEFORE,
    WORK_TODAY,
    HISTORY_TWO,
];
const CUT_SESSIONS: Files = &[PLAIN, TASKS, ("work/sessions.json", "{\"sessions\": [")];
const CUT_LOOPS: Files = &[PLAIN, TASKS, ("day/loops.json", "{\"loops\": [")];
const CUT_TEAM: Files = &[PLAIN, TASKS, ("work/team.yaml", "team:\n- name: [\n")];
const CUT_GROWTH: Files = &[PLAIN, TASKS, ("growth/days.jsonl", "{\"day\": \n")];
/// Written after the setup, which itself refuses a damaged machine record.
const CUT_MACHINE: (&str, &str) = ("machine.yaml", "role: [\n");
const CUT_WORK: Files = &[PLAIN, TASKS, ("day/work-2026-11-30.json", "{\"rows\": [")];
const CUT_HISTORY: Files = &[PLAIN, TASKS, ("day/work-history.json", "{\"days\":")];

/// The pinned Python runs from another checkout than the built program.
fn used(id: &'static str, files: Files) -> Home {
    after(id, files, &[&["init"]])
}

fn after(id: &'static str, files: Files, cli: &'static [&'static [&'static str]]) -> Home {
    let mut h = home(Setup { id, cli, files }, false);
    native_checkout(&mut h);
    h
}

fn damaged(h: &Home, args: &[&str], file: &str, line: usize, wrong: &str, repaired: &str) {
    restore(h);
    let tree = || {
        let mut files = Vec::new();
        sealed_day::tree(&h.data, &mut files);
        files
    };
    let before = tree();
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, h);
    let traps = tempfile::tempdir().unwrap();
    let tool = traps.path().join("unexpected");
    std::fs::write(
        &tool,
        "#!/bin/sh\necho called >> \"$HOME/called\"\nexit 9\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    for name in [
        "python", "python3", "open", "xdg-open", "sendmail", "curl", "gh", "git",
    ] {
        std::os::unix::fs::symlink(&tool, traps.path().join(name)).unwrap();
    }
    cmd.env("PATH", traps.path())
        .env("BROWSER", &tool)
        .env("CAREERBREW_NATIVE_PYTHON", &tool);
    let result = cmd.args(args).output().unwrap();
    assert!(!h.home.join("called").exists());
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty());
    let detail = if line == 0 {
        format!("item 1, key {wrong}: cannot open the sealed record (fix: restore the file and its matching key from a backup)")
    } else if file == "settings.yaml" {
        format!("line {line}: {wrong} (fix: careerbrew config set work_days 0,1,2,3,4)")
    } else {
        format!("line {line}: {wrong} (fix: restore it from a backup)")
    };
    assert_eq!(
        String::from_utf8(result.stderr).unwrap(),
        format!("error: {file}, {detail}. Nothing was changed.\n")
    );
    assert_eq!(tree(), before);
    std::fs::write(h.data.join(file), repaired).unwrap();
    base(&mut cmd, h);
    let result = cmd.output().unwrap();
    assert!(result.status.success(), "{result:?}");
    restore(h);
}

#[test]
fn start_uses_the_selected_ladder_in_the_data_folder() {
    strict(NOW);
    let h = used("day-records-ladder", &[PLAIN, TASKS]);
    let ladder = std::fs::read_to_string(repo().join("knowledge/ladders/generic-swe.yaml"))
        .unwrap()
        .replacen("id: generic-swe", "id: sample-ladder", 1)
        .replacen("weight: 2", "weight: 9", 1)
        .replacen("Fix root causes with regression tests; reduce a flaky or slow suite and record the before/after number.", "Run the sample recovery drill.", 1);
    late(&h, ("ladders/sample-ladder.yaml", &ladder));
    late(
        &h,
        (
            "settings.yaml",
            "ladder: sample-ladder\ntarget_level: senior\n",
        ),
    );
    let result = run(&h, START, &Side::Native, false);
    assert_eq!(result.code, Some(0), "{}", result.stdout);
    let snapshot: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("changes/snapshot.json")).unwrap())
            .unwrap();
    assert!(snapshot["ladders"]["sample-ladder"].is_string());
    let log = std::fs::read_to_string(h.data.join("day/log-2026-11-30.md")).unwrap();
    assert!(
        log.contains("This quarter: Code quality and reliability: Run the sample recovery drill."),
        "{log}"
    );
}

#[test]
fn start_reads_calendar_fields_by_value() {
    strict(NOW);
    let file = "day/calendars.yaml";
    let start = &["start", "--no-refresh", "--no-watch", "--no-web"];
    for value in ["null", "{}", "[]", "0", "false", "''"] {
        let h = used("empty-calendar-path", &[PLAIN, TASKS]);
        late(
            &h,
            (file, &format!("calendars:\n- kind: ics\n  path: {value}\n")),
        );
        let result = run(&h, start, &Side::Native, false);
        assert_eq!(result.code, Some(0), "{value}: {result:?}");
        assert!(
            result
                .events
                .iter()
                .any(|event| event.contains("calendar.error")
                    && event.contains("ics")
                    && event.contains("keyerror")),
            "{value}: {result:?}"
        );
        assert!(h.data.join("day/log-2026-11-30.md").is_file());
    }

    let mut h = used("calendar-url-fallback", &[PLAIN, TASKS]);
    let source = h.home.join("linked.ics");
    std::fs::write(&source, "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:link\nSUMMARY:Linked meeting\nDTSTART:20261130T070000\nDTEND:20261130T073000\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
    with_env(
        &mut h,
        "SYNTHETIC_ICS",
        &format!("file://{}", source.display()),
    );
    late(
        &h,
        (
            file,
            "calendars:\n- {kind: ics, path: {}, url: 'env:SYNTHETIC_ICS'}\n",
        ),
    );
    let result = run(&h, START, &Side::Native, false);
    assert_eq!(result.code, Some(0), "{result:?}");
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    assert!(rows.contains("Linked meeting"));

    for value in ["7", "true", "[private]", "{name: private}", "1.5"] {
        let h = used("invalid-calendar-path", &[PLAIN, TASKS]);
        late(
            &h,
            (file, &format!("calendars:\n- kind: ics\n  path: {value}\n")),
        );
        assert_damage(&h, START, "error: day/calendars.yaml, line 3: key path must be text (fix: write the path to an ICS file as text). Nothing was changed.");
        std::fs::copy(&source, h.home.join("sample.ics")).unwrap();
        late(
            &h,
            (file, "calendars:\n- kind: ics\n  path: ~/sample.ics\n"),
        );
        assert_eq!(run(&h, START, &Side::Native, false).code, Some(0));
    }
}

#[test]
fn invalid_calendar_stops_start_before_due_sources_write() {
    strict(NOW);
    let h = used("bad-calendar-list", &[PLAIN, TASKS]);
    late(
        &h,
        ("day/calendars.yaml", "# Saved calendar\ncalendars: 0\n"),
    );
    common::assert_damage(&h,START,"error: day/calendars.yaml, line 2: calendars must be a list (fix: restore the file from a backup). Nothing was changed.");
}

#[test]
fn optional_sources_fail_independently_and_keep_the_last_successful_mail_check() {
    strict(NOW);
    for args in [START, ONCE] {
        for (file, text, source, class) in [
            ("mail.yaml", "accounts: 3\n", "mail", "TypeError"),
            (
                "day/calendars.yaml",
                "calendars: 3\n",
                "calendar",
                "TypeError",
            ),
            ("mail.yaml", "accounts: [\n", "mail", "ParserError"),
            (
                "day/calendars.yaml",
                "calendars: [\n",
                "calendar",
                "ParserError",
            ),
        ] {
            let h = used("start-source-list", &[PLAIN, TASKS]);
            late(&h, (file, text));
            late(
                &h,
                (
                    "day/cursors.json",
                    r#"{"mail":{"last_good":"2026-01-01T00:00:00"}}"#,
                ),
            );
            if args == START && source == "calendar" {
                let wrong = if class == "ParserError" {
                    "invalid YAML in the calendars record"
                } else {
                    "calendars must be a list"
                };
                assert_damage(&h, START,&format!("error: day/calendars.yaml, line 1: {wrong} (fix: restore the file from a backup). Nothing was changed."));
                continue;
            }
            let result = run(&h, args, &Side::Native, false);
            assert_eq!(result.code, Some(0), "{args:?} {file}: {}", result.stdout);
            let cursors: serde_json::Value =
                serde_json::from_slice(&std::fs::read(h.data.join("day/cursors.json")).unwrap())
                    .unwrap();
            assert_eq!(cursors[source]["ok"], false, "{cursors}");
            assert_eq!(cursors[source]["error"], class);
            assert_eq!(cursors["changes"]["ok"], true);
            assert!(
                result
                    .events
                    .iter()
                    .any(|event| event.contains("day.source.error") && event.contains(source)),
                "{:?}",
                result.events
            );
            if source == "mail" {
                assert_eq!(cursors["mail"]["last_good"], "2026-01-01T00:00:00");
                assert_eq!(cursors["calendar"]["ok"], true);
            } else {
                assert_eq!(cursors["mail"]["ok"], true);
            }
            assert_eq!(
                h.data.join("day/log-2026-11-30.md").is_file(),
                source == "mail"
            );
            if source == "calendar" {
                assert!(!h.data.join("day/plan-2026-11-30.json").exists());
                assert!(result
                    .events
                    .iter()
                    .any(|event| event.contains("day.source.error") && event.contains("\"log\"")));
            }
        }
    }
}

#[test]
fn a_broken_calendar_preserves_meetings_logs_and_suggestion_state() {
    strict(NOW);
    let plan = (
        "day/plan-2026-11-30.json",
        r#"{"day":"2026-11-30","schedule":[],"meetings":[{"title":"Synthetic meeting","start":"2026-11-30T09:00+00:00","end":"2026-11-30T10:00+00:00"}]}"#,
    );
    let log = ("day/log-2026-11-30.md", "# Synthetic meeting\n");
    for args in [
        START,
        ONCE,
        &["__day-watch", "--interval=1", "--turns=1"][..],
    ] {
        let h = used("start-preserve-calendar", &[PLAIN, TASKS]);
        for file in [
            plan,
            log,
            // Fresh evidence forces a rebuild even with a log on disk.
            (
                "work/evidence.jsonl",
                r#"{"at":"2026-11-30T08:20:00Z","id":"note:new","kind":"note","origin":"user","tags":["delivery"],"title":"Synthetic change"}
"#,
            ),
            ("day/calendars.yaml", "calendars: 3\n"),
            (
                "day/watch.json",
                r#"{"state":"on","last_plan_day":"2026-11-29","last_suggestion":"task:previous"}"#,
            ),
        ] {
            late(&h, file);
        }
        if args == START {
            assert_damage(&h,START,"error: day/calendars.yaml, line 1: calendars must be a list (fix: restore the file from a backup). Nothing was changed.");
            continue;
        }
        let result = run(&h, args, &Side::Native, false);
        assert_eq!(result.code, Some(0), "{args:?} {}", result.stdout);
        for (file, text) in [plan, log] {
            assert_eq!(
                std::fs::read(h.data.join(file)).unwrap(),
                text.as_bytes(),
                "{args:?} {file}"
            );
        }
        let read = |path: &str| {
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(h.data.join(path)).unwrap())
                .unwrap()
        };
        let cursors = read("day/cursors.json");
        assert_eq!(cursors["calendar"]["ok"], false, "{args:?} {cursors}");
        assert_eq!(cursors["mail"]["ok"], true);
        assert!(h.data.join("day/2026-11-30.jsonl").is_file(), "{args:?}");
        let state = read("day/watch.json");
        assert_eq!(state["last_plan_day"], "2026-11-29");
        assert_eq!(state["last_suggestion"], "task:previous");
        assert!(!h.data.join("day/suggestions.jsonl").exists());
    }
}

#[test]
fn skipped_mail_neither_stops_start_nor_changes_status() {
    strict(NOW);
    let h = used("start-no-collection", &[PLAIN]);
    late(&h, ("mail.yaml", "accounts: [\n"));
    for args in [
        &["start", "--no-watch", "--no-web", "--no-refresh"][..],
        &["day", "watch", "status"],
    ] {
        let result = run(&h, args, &Side::Native, false);
        assert_eq!(result.code, Some(0), "{args:?}: {}", result.stdout);
        assert!(!h.data.join("day/cursors.json").exists());
    }
}

#[test]
fn a_throttled_account_is_not_polled() {
    strict(NOW);
    let h = used("start-throttled", &[PLAIN, TASKS]);
    late(
        &h,
        (
            "mail.yaml",
            "accounts:\n- {kind: imap, host: mail.example.invalid}\n",
        ),
    );
    late(
        &h,
        (
            "day/cursors.json",
            r#"{"mail":{"at":"2099-01-01T00:00:00","ok":true}}"#,
        ),
    );
    let result = run(&h, ONCE, &Side::Native, false);
    assert_eq!(result.code, Some(0));
    let cursors: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(
        cursors["mail"],
        serde_json::json!({"at":"2099-01-01T00:00:00","ok":true})
    );
    assert_eq!(cursors["changes"]["ok"], true);
}

#[test]
fn a_sealed_team_still_stops_start_before_writes() {
    strict(NOW);
    let h = used("start-sealed-team", &[PLAIN]);
    late(
        &h,
        (
            TEAM.0,
            std::str::from_utf8(careerbrew_vault::MAGIC).unwrap(),
        ),
    );
    damaged(&h, START, TEAM.0, 0, "team", TEAM.1);
}

#[test]
fn a_quoted_port_connects_to_the_tracked_server() {
    strict(NOW);
    let peer = fake_web();
    let port = peer.port;
    let h = used("start-no-collection", &[PLAIN]);
    late(
        &h,
        (
            "mail.yaml",
            "accounts:\n- {kind: imap, host: mail.example.invalid}\n",
        ),
    );
    let quoted = format!("{}_{:03}", port / 1000, port % 1000);
    late(&h, ("settings.yaml", &format!("serve_port: '{quoted}'\n")));
    late(&h, ("day/web-token.json", TOKEN));
    late(
        &h,
        (
            "day/web.json",
            &format!(
                r#"{{"pid":{},"port":{port},"kind":"native","build":"fixture-{}"}}"#,
                peer.pid(),
                u128::MAX
            ),
        ),
    );
    let result = run(
        &h,
        &["start", "--no-watch", "--no-refresh"],
        &Side::Native,
        false,
    );
    assert_eq!(result.code, Some(0));
    assert!(!h.data.join("day/cursors.json").exists());
    let summary: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("out/reports/latest.json")).unwrap())
            .unwrap();
    let web = summary["done"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "web")
        .unwrap();
    assert_eq!(
        web["evidence"],
        format!("http://127.0.0.1:{quoted}/ (local only, token-guarded)")
    );
}

#[test]
fn startup_collects_an_ended_meeting_with_a_saved_team() {
    strict(NOW);
    let h = used("start-team-calendar", &[PLAIN, TEAM, TASKS]);
    late(&h, ("mail.yaml", "accounts: 3\n"));
    late(
        &h,
        (
            "work/feed-rules.yaml",
            "rules:\n- {name: mates, when: {team: true}, personal: true}\n",
        ),
    );
    std::fs::write(h.home.join("sample.ics"), "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:u1\nSUMMARY:sample-mate sync\nDTSTART:20261130T070000\nDTEND:20261130T073000\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
    late(
        &h,
        (
            "day/calendars.yaml",
            "calendars:\n- {kind: null}\n- {kind: 2}\n- {kind: true}\n- {kind: ''}\n- {kind: [other]}\n- {kind: {}}\n- kind: ics\n  path: ~/sample.ics\n",
        ),
    );
    let result = run(&h, START, &Side::Native, false);
    assert_eq!(result.code, Some(0));
    let cursors: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(cursors["mail"]["ok"], false);
    assert!(cursors["mail"].get("last_good").is_none());
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    assert!(rows.lines().any(|line| {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        row["kind"] == "meeting" && row["title"] == "sample-mate sync" && row["personal"] == true
    }));
}

/// Native gives the answer Python gave for this home.
fn compare(h: &Home, args: &[&str], label: &str) {
    let start = oracle::start_with(h, args, |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let want = oracle::answer(
        &format!("day-records/{label}"),
        serde_json::json!([start]),
        || {
            let expected = run(h, args, &Side::Python, false);
            serde_json::json!({"args": args, "python": oracle::result(&expected)})
        },
    );
    assert_eq!(want["args"], serde_json::json!(args));
    let cut = [
        "day-records-machine-",
        "day-records-team-",
        "day-records-team-number-",
        "day-records-second-",
    ]
    .iter()
    .any(|start| label.starts_with(start));
    if cut && !label.starts_with("day-records-machine-empty-") {
        if label.contains("machine") {
            damaged(
                h,
                args,
                MACHINE.0,
                1,
                "invalid YAML in the role record",
                MACHINE.1,
            );
        } else if label.contains("team-number") {
            damaged(h, args, TEAM.0, 1, "team must be a list", TEAM.1);
        } else {
            damaged(
                h,
                args,
                TEAM.0,
                2,
                "invalid YAML in the team record",
                TEAM.1,
            );
        }
        return;
    }
    let direct = run(h, args, &Side::Native, false);
    assert_eq!(oracle::result(&direct), want["python"], "{label}: {args:?}");
}

/// `sources: {}` lists no source, and Python starts on it (#2892).
#[test]
fn an_empty_sources_map_starts_as_python_does() {
    strict(NOW);
    let h = used("start-empty-sources-map", &[PLAIN, TASKS]);
    late(&h, ("work/sources.yaml", "sources: {}\n"));
    compare(&h, START, "day-records-sources-map-start");
    compare(&h, ONCE, "day-records-sources-map-once");
}

#[test]
fn daily_work_records_need_no_python() {
    strict(NOW);
    let cases: [(&'static str, Files); 10] = [
        ("day-records-plain", &[PLAIN, TASKS]),
        ("day-records-one", ONE_DAY),
        ("day-records-two", TWO_DAYS),
        ("day-records-sessions", CUT_SESSIONS),
        ("day-records-loops", CUT_LOOPS),
        ("day-records-team", CUT_TEAM),
        ("day-records-growth", CUT_GROWTH),
        ("day-records-machine", &[PLAIN, TASKS]),
        ("day-records-work", CUT_WORK),
        ("day-records-history", CUT_HISTORY),
    ];
    for (id, files) in cases {
        let h = used(id, files);
        if id == "day-records-machine" {
            std::fs::write(h.data.join(CUT_MACHINE.0), CUT_MACHINE.1).unwrap();
            keep(&h);
        }
        compare(&h, START, &format!("{id}-start"));
        compare(&h, ONCE, &format!("{id}-once"));
    }
}

/// Written after the setup.
const NUMBER_TEAM: (&str, &str) = ("work/team.yaml", "team: 5\n");
const EMPTY_MACHINE: (&str, &str) = ("machine.yaml", "");
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\nlabel: work\n");
const CUT_TEAM_LATE: (&str, &str) = ("work/team.yaml", "team:\n- name: [\n");

/// Writes `file` into the home after its setup.
fn late(h: &Home, file: (&str, &str)) {
    let path = h.data.join(file.0);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file.1).unwrap();
    keep(h);
}

#[test]
fn team_damage_and_both_machine_records_are_checked_before_start() {
    strict(NOW);
    for (id, file) in [
        ("day-records-team-number", NUMBER_TEAM),
        ("day-records-machine-empty", EMPTY_MACHINE),
        ("day-records-corporate", CORPORATE),
    ] {
        let h = used(id, &[PLAIN, TASKS]);
        late(&h, file);
        compare(&h, START, &format!("{id}-start"));
        compare(&h, ONCE, &format!("{id}-once"));
    }
}

/// A later run of the day has today's log and may not save one again.
#[test]
fn a_second_run_reads_the_team_and_machine_records_first() {
    strict(NOW);
    for (id, file) in [
        ("day-records-second-team", CUT_TEAM_LATE),
        ("day-records-second-machine", CUT_MACHINE),
    ] {
        let h = after(id, &[PLAIN, TASKS], &[&["init"], &["day", "watch", "once"]]);
        late(&h, file);
        compare(&h, ONCE, &format!("{id}-once"));
    }
}

/// The refresh of this start replans the promotion, and `changes` or `prep`
/// is a link to a folder outside the data folder (#1835).
#[test]
fn a_start_that_replans_in_a_home_with_a_linked_folder() {
    strict(NOW);
    for (id, folder) in [
        ("day-records-linked-changes", "changes"),
        ("day-records-linked-prep", "prep"),
    ] {
        let h = after(id, &[PLAIN], &[START]);
        // The shipped ladder reads as changed since the last start.
        let path = h.data.join("changes/snapshot.json");
        let mut snapshot: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
        std::fs::write(&path, snapshot.to_string()).unwrap();
        age_cursors(&h);
        let link = h.data.join(folder);
        let kept = h.data.join(format!("../kept-{folder}"));
        if link.is_dir() {
            std::fs::rename(&link, &kept).unwrap();
        } else {
            std::fs::create_dir_all(&kept).unwrap();
        }
        let target = format!("../kept-{folder}");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        keep(&h);
        same(&h, START, false, id);
        assert!(std::fs::read_link(&link).is_ok_and(|to| to.to_str() == Some(&target)));
        // This is a ladder refresh. It writes the snapshot, and the `prep` case
        // proves only that the link stays. A company or page pivot can write
        // `prep/stale.json`, and this case has none.
        if folder == "changes" {
            assert!(kept.join("snapshot.json").is_file(), "{id}");
        }
    }
}

/// The linked `changes` folder takes no new file. Python records the error
/// for that source and finishes the start.
#[test]
fn a_start_beside_a_read_only_changes_folder_matches_python() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let h = after("day-records-read-only-changes", &[PLAIN], &[START]);
    let path = h.data.join("changes/snapshot.json");
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    std::fs::write(&path, snapshot.to_string()).unwrap();
    age_cursors(&h);
    // Outside the copied home, so a run can be restored over it.
    let kept = h.home.parent().unwrap().with_file_name("read-only");
    std::fs::rename(h.data.join("changes"), &kept).unwrap();
    std::os::unix::fs::symlink("../../read-only", h.data.join("changes")).unwrap();
    let mode =
        |bits| std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(bits)).unwrap();
    assert!(
        h.data.join("changes/snapshot.json").is_file(),
        "the link resolves"
    );
    mode(0o500);
    keep(&h);
    same(&h, START, false, "a read-only changes folder");
    mode(0o700);
}

/// Settings of daily use, as `config set` writes them (#1835).
const DAILY_SETTINGS: [(&str, &str); 4] = [
    (
        "day-records-settings-daily",
        "ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\nnotify_events: true\nwork_days: [0, 1, 2, 3, 4]\nstandup_minutes: 10\nwork_wrap_minutes: 20\n",
    ),
    (
        "day-records-settings-own-hours",
        "timezone: Etc/UTC\nwork_start: '10:00'\nwork_end: '16:00'\n",
    ),
    ("day-records-settings-empty", "{}\n"),
    ("day-records-extra-setting", "future_setting: enabled\nwork_start: '10:00'\n"),
];
/// A value no turn takes.
const ODD_SETTINGS: (&str, &str) = ("settings.yaml", "work_days: weekdays\n");

#[test]
fn start_keeps_the_plan_when_one_evidence_source_fails() {
    strict(NOW);
    for (id, source, error) in [
        ("source-list-kind", "kind: []", Some("TypeError")),
        ("source-missing-kind", "name: other", Some("KeyError")),
        ("source-number-kind", "kind: 42", None),
        (
            "source-list-author",
            "kind: gh, author: []",
            Some("TypeError"),
        ),
    ] {
        let h = used(id, &[PLAIN, TASKS]);
        late(
            &h,
            ("work/sources.yaml", &format!("sources:\n- {{{source}}}\n")),
        );
        compare(&h, START, id);
        let cursors: serde_json::Value =
            serde_json::from_slice(&std::fs::read(h.data.join("day/cursors.json")).unwrap())
                .unwrap();
        assert_eq!(cursors["evidence"]["ok"], error.is_none(), "{id}");
        assert_eq!(cursors["evidence"]["error"].as_str(), error, "{id}");
        assert!(h.data.join("day/plan-2026-11-30.json").is_file(), "{id}");
    }
}

#[test]
fn unused_team_keys_do_not_hide_the_team_hours() {
    strict(NOW);
    let id = "extra-team-setting";
    let h = used(id, &[PLAIN, TASKS]);
    late(&h, ("settings.yaml", "selected_team: example\n"));
    late(
        &h,
        (
            "plugins.lock.json",
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
        ),
    );
    late(
        &h,
        (
            "plugins/demo/careerbrew-plugin.yaml",
            "name: demo\nversion: '1'\nteam_settings: teams.yaml\n",
        ),
    );
    late(
        &h,
        (
            "plugins/demo/teams.yaml",
            "example:\n  future_setting: enabled\n  work_start: '11:00'\n",
        ),
    );
    compare(&h, START, id);
}

#[test]
fn a_start_with_daily_settings_matches_python() {
    strict(NOW);
    for (id, text) in DAILY_SETTINGS {
        let h = used(id, &[PLAIN, TASKS]);
        late(&h, ("settings.yaml", text));
        compare(&h, START, &format!("{id}-start"));
    }
    let h = used("day-records-settings-odd", &[PLAIN, TASKS]);
    late(&h, ODD_SETTINGS);
    damaged(
        &h,
        START,
        ODD_SETTINGS.0,
        1,
        "work_days must be weekday numbers 0-6 (Monday=0), comma-separated, for example 0,1,2,3,4",
        "{}\n",
    );
}
