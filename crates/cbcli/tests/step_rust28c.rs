//! Parity cases for the rust-28c native handlers: `"work.focus"`,
//! `"day.pm-grade"` and `"day.send"`.
//!
//! Each case builds a synthetic home with the Python CLI, then compares the
//! native binary and the console script with Python: stdout, exit code,
//! data-root files and event rows. The port serves a home whose only
//! career data is its task list, so every other home must be refused. All cases live in one
//! test: `strict` sets the clock for the whole test binary, and the cases
//! need several clocks.
mod common;
#[path = "common/day_home.rs"]
mod day_tools;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;
#[path = "python_need/used.rs"]
mod used;

use common::*;
use oracle::{assert_same, compare_live};
use terminal::assert_same_tty;

/// A home with no `project_priority` and one more file.
fn home_with(id: &'static str, file: (&'static str, &'static str)) -> Home {
    const SETTINGS: &str = "timezone: Etc/UTC\npm_email: owner@example.com\n";
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(Box::new([
            (".plaintext", ""),
            ("settings.yaml", SETTINGS),
            file,
        ])),
    })
}

/// A user ladder that replaces `generic-swe` and has no `senior` level gives
/// no grade and no grade row (#2391).
#[test]
fn a_replaced_ladder_with_no_senior_level_matches_python() {
    const LADDER: &str = "id: generic-swe\nlevels: [junior, staff]\ncompetencies:\n\
        - id: delivery\n  name: Delivery\n  weight: 1\n  signals: {keywords: [shipped]}\n  \
        expect: {junior: 1, staff: 2}\n";
    strict("2026-11-30T10:00:00");
    for (id, args) in [
        (
            "send-replaced-ladder",
            &["day", "send", "--via", "email"][..],
        ),
        ("grade-replaced-ladder", &["day", "pm-grade"][..]),
    ] {
        let home = home_with(id, ("ladders/generic-swe.yaml", LADDER));
        assert!(assert_same(&home, args, true, id));
    }
}

/// The file an expired Outlook sign-in leaves does not stop either command.
#[test]
fn an_expired_outlook_sign_in_stops_no_send_and_no_grade() {
    strict("2026-11-30T10:00:00");
    for (id, args) in [
        (
            "send-expired-sign-in",
            &["day", "send", "--via", "email"][..],
        ),
        ("grade-expired-sign-in", &["day", "pm-grade"][..]),
    ] {
        let home = home_with(id, ("work/outlook-auth.json", r#"{"reconnect":true}"#));
        assert!(assert_same(&home, args, true, id));
    }
}

fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    native_checkout(&mut home);
    home
}

const FORMS: &[&[&str]] = &[
    &["work", "focus"],
    &["day", "pm-grade"],
    &["day", "pm-grade", "--json"],
    &["day", "pm-grade", "--record"],
    &["day", "pm-grade", "--json", "--record"],
    &["day", "send"],
    &["day", "send", "--via", "slack"],
    &["day", "send", "--via", "email"],
];

fn served_everywhere(id: &'static str, cli: &'static [&'static [&'static str]]) {
    let home = prepare_setup(&Setup {
        id,
        cli,
        files: &[],
    });
    for args in FORMS {
        assert!(assert_same(&home, args, true, id));
    }
}

#[test]
fn pm_reports_keep_the_pinned_clock_across_zone_boundaries() {
    strict("2026-10-21T01:00+00:00");
    let home = prepare_setup(&Setup {
        id: "pm-pinned-offset",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/GMT+4\nrun_pages: false\n"),
        ],
    });
    for args in [
        &["day", "pm-grade", "--record"][..],
        &["day", "send"],
        &["day", "send", "--via", "email"],
    ] {
        assert_same(&home, args, true, "PM pin across midnight");
    }
}

/// A home in daily use (#1995): the focus page, the grade and the update are
/// native beside the records of other features.
fn the_used_home_is_served() {
    strict("2026-12-03T10:00:00");
    let mut home = prepare_setup(&Setup {
        id: "used-day",
        cli: &[&["init"]],
        files: &[],
    });
    used::fill(&home);
    keep(&home);
    home.oracle_inputs.extend(
        [
            "sample.ics",
            "sample",
            "sample-repo/deploy.py",
            "sample-repo/tests/test_deploy.py",
        ]
        .map(|name| home._dir.path().join("snap/home").join(name)),
    );
    for args in FORMS {
        assert!(assert_same(&home, args, true, "used-day"));
    }
}

/// A broken work file stops the grade and update before either writes.
fn unreadable_session_records_are_refused() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text) in [
        ("sessions-list", "work/sessions.json", "[]"),
        (
            "sessions-row",
            "work/sessions.json",
            "{\"sessions\": [{\"id\": \"a\"}], \"claims\": []}",
        ),
        ("claim-time", "work/sessions.json", r#"{"claims":[{"session":"a","resource":"r","until":"yesterday"}]}"#),
        ("work-map-id", "day/work-2026-11-30.json", r#"{"questions":[{"id":{"a":1}}]}"#),
        ("work-text", "day/work-2026-11-30.json", "{"),
        (
            "sessions-ended",
            "work/sessions.json",
            "{\"sessions\": [{\"id\": \"a\", \"project\": \"p\", \"day\": \"2026-11-30\", \"started\": \"2026-11-30T09:00:00+00:00\", \"ended\": \"yesterday\"}], \"claims\": []}",
        ),
        (
            "sessions-day",
            "work/sessions.json",
            "{\"sessions\": [{\"id\": \"a\", \"project\": \"p\", \"day\": \"2026-1-5\", \"started\": \"2026-11-30T09:00:00+00:00\", \"ended\": \"\"}], \"claims\": []}",
        ),
        (
            "work-id",
            "day/work-2026-11-30.json",
            "{\"questions\": [{\"id\": [1]}]}",
        ),
    ] {
        let files = [(".plaintext", ""), (rel, text)];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        for args in [&["day", "pm-grade"][..], &["day", "send"]] {
            let key = match id {
                "work-text" => "work",
                "work-id" | "work-map-id" => "id",
                "sessions-list" => "sessions",
                "sessions-row" => "project",
                "sessions-day" => "day",
                "sessions-ended" => "ended",
                "claim-time" => "until",
                _ => unreachable!(),
            };
            check_damage(&home, args, rel, key, &format!("item 1, key {key}"));
            let repaired = if rel == "work/sessions.json" {
                "{}"
            } else {
                // Python drops questions with a false ID before indexing.
                r#"{"questions":[{"id":[]},{"id":{}}]}"#
            };
            std::fs::write(home.data.join(rel), repaired).unwrap();
            assert_pm_recovered(&home,args,id);
        }
    }
}

fn assert_pm_recovered(home: &Home, args: &[&str], id: &str) {
    let answer = observe_current(home, args, &Side::Native);
    if args[1] == "send" {
        assert_eq!(answer.code, Some(2), "{id}");
        assert!(answer.stdout.contains("not sent: add --yes"), "{id}");
    } else {
        assert_eq!(answer.code, Some(0), "{id}");
    }
}

fn session_identities_are_checked() {
    use serde_json::json;
    strict("2026-11-30T10:00:00");
    let rel = "work/sessions.json";
    let home = prepare_setup(&Setup {
        id: "pm-identities",
        cli: &[],
        files: &[(".plaintext", ""), ("work/sessions.json", "{}")],
    });
    let first = json!({"id":"s1","project":"p","day":"2026-11-30",
        "started":"2026-11-30T09:00:00+00:00","ended":"",
        "record_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "project_incarnation":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"});
    let mut second = first.clone();
    second["id"] = json!("s2");
    second["record_id"] = json!("cccccccccccccccccccccccccccccccc");
    for args in [&["day", "pm-grade"][..], &["day", "send"]] {
        restore(&home);
        let save = |row: &serde_json::Value| {
            std::fs::write(
                home.data.join(rel),
                json!({"sessions":[first,row]}).to_string(),
            )
            .unwrap()
        };
        for (key, value) in [
            ("project_incarnation", None),
            ("record_id", None),
            ("record_id", Some(first["record_id"].clone())),
            ("record_id", Some(json!("invalid"))),
            ("record_id", Some(json!(null))),
        ] {
            let mut broken = second.clone();
            if let Some(v) = value {
                broken[key] = v;
            } else {
                broken.as_object_mut().unwrap().remove(key);
            }
            save(&broken);
            assert_damage(&home,args,&format!("error: {rel}, item 2, key {key}: invalid {key} (fix: restore it from a backup). Nothing was changed."));
        }
        save(&second);
        assert_pm_recovered(&home, args, rel);
    }
}

fn carried_questions_are_checked_oldest_first() {
    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "pm-carried",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/work-2026-11-15.json", "{"),
            (
                "day/work-2026-11-16.json",
                r#"{"questions":[{"id":[]},{"id":[1]}]}"#,
            ),
            (
                "day/work-2026-11-29.json",
                r#"{"questions":[{"id":{"nested":1}}]}"#,
            ),
            ("day/work-2026-11-30.json", r#"{"questions":[{"id":[1]}]}"#),
            ("day/work-2026-12-01.json", "{"),
        ],
    });
    for args in [&["day", "pm-grade"][..], &["day", "send"]] {
        restore(&home);
        for (day, item) in [(16, 2), (29, 1), (30, 1)] {
            let rel = format!("day/work-2026-11-{day}.json");
            assert_damage(&home,args,&format!("error: {rel}, item {item}, key id: invalid id (fix: restore it from a backup). Nothing was changed."));
            std::fs::write(home.data.join(rel), "{}").unwrap();
        }
        assert_pm_recovered(&home, args, "pm-carried");
    }
}

/// Python stops on these files, or answers in another way. The check reads
/// YAML itself for a goal date: in JSON an unquoted date looks like text.
fn check_damage(home: &Home, args: &[&str], rel: &str, key: &str, place: &str) {
    restore(home);
    assert_damage(home,args,&format!("error: {rel}, {place}: invalid {key} (fix: restore it from a backup). Nothing was changed."));
}
fn broken_files_python_reads_are_refused() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text) in [
        (
            "goal-date",
            "goals.yaml",
            "queue: [{id: a, kind: interview, title: t, date: 2026-12-10}]\n",
        ),
        ("goal-item", "goals.yaml", "queue: [1, 2]\n"),
        ("machine-list", "machine.yaml", "[1]\n"),
        ("machine-number", "machine.yaml", "5\n"),
        ("tasks-list", "work/tasks.yaml", "[1]\n"),
        ("tasks-empty", "work/tasks.yaml", "tasks:\n"),
        ("tasks-number", "work/tasks.yaml", "tasks: 5\n"),
        ("tasks-row", "work/tasks.yaml", "tasks: [5]\n"),
        ("evidence-row", "work/evidence.jsonl", "[1]\n"),
    ] {
        let files = [(".plaintext", ""), (rel, text)];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        for args in [&["work", "focus"][..], &["day", "pm-grade"]] {
            match id {
                "goal-item" => check_damage(&home, args, rel, "queue", "line 1"),
                "tasks-list" => check_damage(&home, args, rel, "tasks", "item 1, key tasks"),
                "tasks-empty" | "tasks-number" | "tasks-row" => {
                    check_damage(&home, args, rel, "tasks", "line 1")
                }
                "evidence-row" => check_damage(&home, args, rel, "evidence", "line 1"),
                _ => assert_refused(&home, args, id),
            }
        }
    }
}

/// Shapes of a saved record that Python stops on (#2121): native stops by
/// name too, or hands over.
fn damaged_records_of_the_focus_family_are_refused() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text) in [
        ("long-term-false", "goals.yaml", "long_term: false\n"),
        ("long-term-empty", "goals.yaml", "long_term:\n"),
        (
            "calendar-owner",
            "day/calendars.yaml",
            "calendars: [{me: 5}]\n",
        ),
        (
            "note-date",
            "work/evidence.jsonl",
            "{\"title\": \"design\", \"tags\": [\"design\"], \"at\": \"2026-11-29\"}\n",
        ),
        (
            "note-null",
            "work/evidence.jsonl",
            "{\"title\": \"design\", \"tags\": [\"design\"], \"at\": null}\n",
        ),
        ("note-title", "work/evidence.jsonl", "{\"title\": []}\n"),
        ("note-tags", "work/evidence.jsonl", "{\"tags\": 5}\n"),
        ("plan-folder", "day/plan-2026-11-30.json/x", ""),
        (
            "plan-step",
            "day/plan-2026-11-30.json",
            "{\"schedule\": [{\"task\": \"goal:exercise\"}]}",
        ),
        ("work-folder", "day/work-2026-11-20.json/x", ""),
        ("tasks-folder", "work/tasks.yaml/x", ""),
        ("metrics-folder", "metrics.jsonl/x", ""),
        (
            "task-links",
            "work/tasks.yaml",
            "tasks: [{id: t1, links: 5}]\n",
        ),
        (
            "task-link",
            "work/tasks.yaml",
            "tasks: [{id: t1, links: [5]}]\n",
        ),
        (
            "project-empty",
            "work/projects.yaml",
            "projects: {alpha: {}}\n",
        ),
        (
            "project-sources",
            "work/projects.yaml",
            "projects: {alpha: {sources: 5}}\n",
        ),
        (
            "project-promise",
            "work/projects.yaml",
            "projects: {alpha: {sources: [], promise: 5}}\n",
        ),
    ] {
        let files = [(".plaintext", ""), (rel, text)];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        // Only the focus page reads today's plan, and only the update a
        // promise.
        let commands: &[&[&str]] = match id {
            "plan-step" => &[&["work", "focus"]],
            "project-promise" => &[&["day", "pm-grade"], &["day", "send"]],
            _ => &[&["work", "focus"], &["day", "pm-grade"], &["day", "send"]],
        };
        for args in commands {
            let (key, place) = match id {
                "long-term-empty" | "long-term-false" => ("long_term", "line 1"),
                "calendar-owner" => ("me", "line 1"),
                "note-date" | "note-null" => ("at", "line 1"),
                "note-title" => ("title", "line 1"),
                "note-tags" => ("tags", "line 1"),
                "plan-folder" if args[0] == "work" => ("schedule", "item 1, key schedule"),
                "work-folder" if args[0] == "work" => {
                    // Only the PM commands read the saved question window.
                    let focus = observe_current(&home, args, &Side::Native);
                    assert_eq!(focus.code, Some(0), "{focus:?}");
                    continue;
                }
                "work-folder" if args[0] == "day" => ("work", "item 1, key work"),
                "plan-step" => ("title", "item 1, key title"),
                "tasks-folder" => ("tasks", "item 1, key tasks"),
                "task-link" | "task-links" => ("links", "line 1"),
                "project-empty" => ("sources", "item 1, key sources"),
                "project-sources" => ("sources", "line 1"),
                "project-promise" => ("promise", "line 1"),
                _ => {
                    assert_refused_unwritten(&home, args, id);
                    continue;
                }
            };
            check_damage(&home, args, rel.trim_end_matches("/x"), key, place);
        }
    }
    let home = prepare_setup(&Setup {
        id: "day-recovery",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    for (rel, bytes, key, place) in [
        (
            "day/work-2026-11-30.json",
            br#"{"rows":[{}]}"#.as_slice(),
            "step",
            "item 1, key step",
        ),
        (
            "day/log-2026-11-30.md",
            b"\xff".as_slice(),
            "log",
            "item 1, key log",
        ),
        (
            "day/calendars.yaml",
            b"calendars: [{me: 5}]".as_slice(),
            "me",
            "line 1",
        ),
    ] {
        for args in [
            &["day", "pm-grade", "--record"][..],
            &["day", "send", "--via", "email", "--yes"],
        ] {
            restore(&home);
            let file = home.data.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, bytes).unwrap();
            assert_damage(
                &home,
                args,
                &format!("error: {rel}, {place}: invalid {key} (fix: restore it from a backup). Nothing was changed."),
            );
            std::fs::remove_file(file).unwrap();
            assert_eq!(
                observe_current(&home, &["day", "pm-grade"], &Side::Native).code,
                Some(0),
                "{rel}"
            );
        }
    }
    let home = prepare_setup(&Setup {
        id: "level-unknown",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "target_level: sample\n"),
        ],
    });
    assert_same(&home, &["work", "focus"], true, "level-unknown");
}

/// Records with an empty or unusual value that Python reads stay native.
fn shapes_python_reads_are_served() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text) in [
        (
            "links-null",
            "work/tasks.yaml",
            "tasks: [{id: t1, title: Synthetic, links: null}]\n",
        ),
        (
            "links-text",
            "work/tasks.yaml",
            "tasks: [{id: t1, title: Synthetic, links: ['https://example.invalid/x']}]\n",
        ),
        (
            "archived-project",
            "work/projects.yaml",
            "projects: {alpha: {archived_at: '2026-11-01T10:00:00+00:00', tasks: []}}\n",
        ),
        (
            "promise-false",
            "work/projects.yaml",
            "projects: {alpha: {sources: [], tasks: [], promise: false}}\n",
        ),
        (
            "owner-false",
            "day/calendars.yaml",
            "calendars: [{kind: ics, name: a, path: /nonexistent/none.ics, me: false}]\n",
        ),
        // A note that matches no competency has no time to subtract.
        ("note-time", "work/evidence.jsonl", "{\"at\": 5}\n"),
        (
            "note-word",
            "work/evidence.jsonl",
            "{\"id\": \"n\", \"kind\": \"note\", \"title\": \"design\", \"tags\": [\"design\"], \"at\": \"yesterday\"}\n",
        ),
    ] {
        let files = [(".plaintext", ""), (rel, text)];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        let forms: &[&[&str]] = match id {
            // A link can name a repo in the PM line, so the grade and the
            // update leave a home with task links to Python.
            "links-text" => &[&["work", "focus"]],
            _ => &[&["work", "focus"], &["day", "pm-grade"], &["day", "send"]],
        };
        for args in forms {
            assert!(assert_same(&home, args, true, id));
        }
    }
}

const SWITCH_PLAN: (&str, &str) = (
    "out/reports/job-switch-2026-11-01.json",
    r#"{"version":1,"weeks":[{"date":"2026-11-30","stage":"applications"}]}"#,
);

/// A goal makes Python read the exercise records and, with a job-switch plan,
/// the search settings. Damaged ones are Python's.
fn broken_records_behind_a_goal_are_refused() {
    strict("2026-11-30T10:00:00");
    const GOAL: (&str, &str) = (
        "goals.yaml",
        "queue: [{id: a, kind: job-search, title: t}]\n",
    );
    for (id, rel, text) in [
        ("synced-list", "tutor/synced-solved.json", "[1]"),
        ("synced-text", "tutor/synced-solved.json", "{"),
        (
            "attempt-bare",
            "tutor/exercise-attempts.jsonl",
            "{\"exercise\": \"a\"}\n",
        ),
        ("search-text", "jobs/search.json", "{"),
    ] {
        let files = [(".plaintext", ""), GOAL, SWITCH_PLAN, (rel, text)];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        for args in [&["work", "focus"][..], &["day", "pm-grade"]] {
            assert_refused(&home, args, id);
        }
    }
}

/// The control for the refusals above: the same home with good records is
/// served, with Python's answer.
fn good_records_behind_a_goal_are_served() {
    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "good-tutor",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "goals.yaml",
                "queue: [{id: a, kind: job-search, title: t}]\n",
            ),
            ("out/reports/job-switch-2026-11-01.json", "{}"),
            ("tutor/synced-solved.json", "{\"exercises\": [\"a\"]}"),
            (
                "tutor/exercise-attempts.jsonl",
                "{\"exercise\": \"b\", \"score\": 1.0, \"correct\": true, \"seconds\": 60}\n",
            ),
            ("jobs/search.json", "{}"),
        ],
    });
    for args in [&["work", "focus"][..], &["day", "pm-grade"]] {
        // Replay the recorded empty report, then exercise the same plan as search-text.
        assert!(assert_same(&home, args, true, "good-tutor"));
        restore(&home);
        std::fs::write(home.data.join(SWITCH_PLAN.0), SWITCH_PLAN.1).unwrap();
        let out = native_command(&home, args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }
}

/// A pasted U+2028 ends a line, as Python's `str.splitlines` reads it (#1889).
fn a_line_separator_splits_graded_lines() {
    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "grade-line-separator",
        cli: &[],
        files: &[(
            "day/pm-2026-11-30.md",
            "Today:\n- Shipped a synthetic design doc.\u{2028}- Fixed a synthetic incident.\n",
        )],
    });
    for args in [
        &["day", "pm-grade", "--json"][..],
        &["day", "pm-grade", "--json", "--record"],
        &["day", "pm-grade", "--record"],
    ] {
        assert!(assert_same(&home, args, true, "grade-line-separator"));
    }
    assert_same_tty(&home, &["day", "pm-grade", "--json"], "owner line texts");
}

fn damaged_send_marks_stop_before_the_day_log_is_saved() {
    strict("2026-11-30T10:00:00");
    const TODAY: &str = "day/pm-sending-2026-11-30.json";
    const PRIOR: &str = "day/pm-sending-2026-11-29.json";
    const SETTINGS: (&str, &str) = ("settings.yaml", "pm_slack: '#synthetic'\n");
    for (record, files) in [
        (TODAY, &[SETTINGS, (TODAY, "{")][..]),
        (PRIOR, &[SETTINGS, (PRIOR, "{")][..]),
    ] {
        let home = prepare_setup(&Setup {
            id: "damaged-send-marks",
            cli: &[],
            files,
        });
        for side in [Side::Native, Side::Console]
            .into_iter()
            .take(if oracle::recording() { 2 } else { 1 })
        {
            let got = observe(&home, &["day", "send", "--yes", "--again"], &side);
            assert_eq!(got.code, Some(2), "{got:?}");
            assert!(got.stdout.contains("restore it from a good backup"));
            assert_eq!(std::fs::read(home.data.join(record)).unwrap(), b"{");
            assert!(!home.data.join("day/log-2026-11-30.md").exists());
        }
    }
}

fn damaged_shown_draft_stops_before_the_day_log_is_saved() {
    strict("2026-11-30T10:00:00");
    const SHOWN: &str = "day/pm-shown-2026-11-30.json";
    let home = prepare_setup(&Setup {
        id: "damaged-shown-draft",
        cli: &[],
        files: &[(SHOWN, "{")],
    });
    for side in [Side::Native, Side::Console]
        .into_iter()
        .take(if oracle::recording() { 2 } else { 1 })
    {
        let seen = observe(&home, &["day", "send", "--via", "email"], &side);
        assert_eq!(seen.code, Some(2), "{seen:?}");
        assert!(seen.stdout.contains("restore it from a good backup"));
        assert_eq!(std::fs::read(home.data.join(SHOWN)).unwrap(), b"{");
        assert!(!home.data.join("day/log-2026-11-30.md").exists());
    }
}

fn send_stops_before_writing_when_a_lock_is_blocked() {
    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "send-blocked-lock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/log-2026-11-30.md", "Existing synthetic log\n"),
            ("work/feed/.keep", ""),
        ],
    });
    for (lock, args) in [
        ("work/feed/.lock", &["day", "send", "--via", "email"][..]),
        (
            "day/.pm-sent-2026-11-27.lock",
            &["day", "send", "--via", "email"],
        ),
        ("day/.pm-sent-2026-11-30.lock", &["day", "send", "--yes"]),
    ] {
        for side in [Side::Native, Side::Console]
            .into_iter()
            .take(if oracle::recording() { 2 } else { 1 })
        {
            restore(&home);
            std::fs::create_dir(home.data.join(lock)).unwrap();
            let mut before = Vec::new();
            walk(&home.data, &home.data, &mut before);
            before.sort();
            let got = observe_current(&home, args, &side);
            assert_eq!(got.code, Some(2), "{got:?}");
            assert!(got.stdout.contains("lock is blocked"), "{got:?}");
            assert_eq!(got.files, before, "changed saved data for {lock}");
        }
    }
}

fn send_compares_owner_content_checks_and_unlinked_refs() {
    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "send-owner-content-checks",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "pm_slack: '#synthetic'\n"),
        ],
    });
    for text in [
        "Ship the synthetic change in 3 hours.",
        "Review synthetic PR #12",
    ] {
        let args = ["day", "send", "--text", text];
        assert_same_tty(&home, &args, "owner sees the content diagnostics");
        assert_same(&home, &args, true, "non-owner sees the diagnostic summary");
    }
}

fn send_uses_the_draft_built_from_saved_results() {
    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "send-saved-results",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\npm_email: owner@example.com\n"),
            ("day/2026-11-30.jsonl", "{\"id\":\"change-1\",\"kind\":\"commit\",\"title\":\"Ship synthetic update\",\"at\":\"2026-11-30T08:00:00Z\"}\n"),
        ],
    });
    let args = ["day", "send", "--via", "email"];
    let (want, _) = compare_live(&home, &args, true, "email from a full saved day");
    assert!(want.stdout.contains("mailto:"), "{want:?}");
}

/// The log rates the saved level, also in a home with no `project_priority`
/// (#2391).
fn send_rates_the_saved_level_without_project_priority() {
    strict("2026-11-30T10:00:00");
    for (id, settings) in [
        (
            "send-staff-level",
            "timezone: Etc/UTC\npm_email: owner@example.com\ntarget_level: staff\n",
        ),
        (
            "send-unknown-level",
            "timezone: Etc/UTC\npm_email: owner@example.com\ntarget_level: sample\n",
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new([(".plaintext", ""), ("settings.yaml", settings)])),
        });
        let args = ["day", "send", "--via", "email"];
        assert!(assert_same(&home, &args, true, id));
    }
}

fn subscribe(home: &mut Home, body: String) -> std::sync::mpsc::Receiver<String> {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let (requests, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let _ = requests.send(std::mem::take(&mut line));
            while reader.read_line(&mut line).is_ok_and(|bytes| bytes > 2) {
                line.clear();
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/calendar\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len(),
            );
        }
    });
    home.aliases
        .push((address.to_string(), "<calendar-server>"));
    with_env(
        home,
        "SYNTHETIC_ICS",
        &format!("http://{address}/calendar.ics"),
    );
    received
}

fn a_remote_calendar_with_extra_dates_matches_python() {
    strict("2026-11-30T10:00:00");
    let mut home = prepare_setup(&Setup {
        id: "calendar-remote-extra-dates",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/calendars.yaml",
                "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n",
            ),
        ],
    });
    let lines = [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:synthetic",
        "BEGIN:VEVENT",
        "UID:synthetic-series",
        "DTSTART:20261124T100000Z",
        "DURATION:PT1H",
        "RRULE:FREQ=WEEKLY;COUNT=3",
        "RDATE:20261130T100000Z,20261130T140000Z",
        "EXDATE:20261130T140000Z",
        "SUMMARY:Synthetic series",
        "END:VEVENT",
        "END:VCALENDAR",
        "",
    ];
    let body = lines.join("\r\n");
    subscribe(&mut home, body);
    for args in [
        &["day", "plan"][..],
        &["day", "next"],
        &["work", "focus"],
        &["day", "pm-grade", "--json"],
        &["day", "send", "--via", "email"],
    ] {
        let inputs = serde_json::json!([oracle::start(&home, args), lines]);
        let key = format!("calendar/{}", oracle::next_case());
        let reply = oracle::answer(&key, inputs, || {
            oracle::result(
                &common::compare_live(&home, args, true, "remote calendar with an extra date").0,
            )
        });
        let want = observe(&home, args, &Side::Native);
        assert_eq!(oracle::result(&want), reply);
        if args == ["work", "focus"] {
            // Neither an empty collection nor a reference source adds a
            // warning. Keep the recorded calendar answer after the fetch.
            restore(&home);
            std::fs::create_dir_all(home.data.join("work")).unwrap();
            std::fs::write(home.data.join("work/projects.yaml"),
                "projects:\n  empty: {title: Empty, tasks: [], sources: {}}\n  notes:\n    title: Notes\n    tasks: []\n    sources: [{kind: memory, ref: note.md, reference: true}]\n").unwrap();
            let mixed = observe_current(&home, args, &Side::Native);
            assert_eq!(mixed.code, want.code);
            assert_eq!(mixed.stdout, want.stdout);
            assert_eq!(mixed.events, want.events);
        }
        if args[1] == "plan" {
            assert!(want.stdout.contains(": 1 meeting(s),"), "{want:?}");
        }
    }
}

/// A made-up plaintext home with one task and the one file under test.
fn day_home(id: &'static str, rel: &'static str, text: &'static str) -> Home {
    let mut files = vec![
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        (rel, text),
    ];
    if rel != "work/tasks.yaml" {
        files.push((
            "work/tasks.yaml",
            "tasks: [{id: t1, title: Alpha task, status: todo, estimate_h: 1}]\n",
        ));
    }
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    })
}

const DAY: &[&str] = &["next", "plan", "log", "end"];

fn assert_recorded_named_stop(home: &Home, args: &[&str], code: i32, rel: &str, label: &str) {
    let key = format!("named-stop/{}", oracle::next_case());
    let python = oracle::answer(&key, oracle::start(home, args), || {
        oracle::result(&observe(home, args, &Side::Python))
    });
    assert_stopped_like(home, args, code, rel, label, oracle::observed(python));
}

/// Python stops on each of these files, so the command names the file and
/// writes nothing (#1995).
fn day_commands_name_a_file_python_stops_on() {
    strict("2026-11-30T10:00:00");
    let not_plan = &["next", "log", "end"][..];
    for (id, rel, text, commands) in [
        ("stop-note-row", "work/evidence.jsonl", "[1]\n", DAY),
        (
            "stop-note-title",
            "work/evidence.jsonl",
            "{\"title\": 5}\n",
            DAY,
        ),
        (
            "stop-note-tags",
            "work/evidence.jsonl",
            "{\"tags\": null}\n",
            DAY,
        ),
        (
            "stop-note-time",
            "work/evidence.jsonl",
            "{\"title\": \"a\", \"tags\": [\"design\"], \"at\": \"2026-11-29\"}\n",
            DAY,
        ),
        (
            "stop-note-tag-map",
            "work/evidence.jsonl",
            "{\"title\": \"a\", \"tags\": [{}]}\n",
            DAY,
        ),
        (
            "stop-note-tag-list",
            "work/evidence.jsonl",
            "{\"title\": \"a\", \"tags\": [[\"x\"]]}\n",
            DAY,
        ),
        ("stop-tasks-text", "work/tasks.yaml", "tasks: soon\n", DAY),
        ("stop-tasks-yaml", "work/tasks.yaml", "tasks: [\n", DAY),
        (
            "stop-tasks-link",
            "work/tasks.yaml",
            "tasks: [{id: t1, title: a, links: [null]}]\n",
            DAY,
        ),
        ("stop-goals-top", "goals.yaml", "[1]\n", DAY),
        ("stop-goals-queue", "goals.yaml", "queue: soon\n", DAY),
        ("stop-goals-long", "goals.yaml", "long_term: false\n", DAY),
        ("stop-projects", "work/projects.yaml", "projects: 5\n", DAY),
        (
            "stop-sources",
            "work/projects.yaml",
            "projects: {alpha: {}}\n",
            not_plan,
        ),
        (
            "stop-inbox",
            "day/inbox.json",
            "{\"items\": 5}",
            &["log", "end"],
        ),
        (
            "stop-handoff",
            "day/handoff-2026-11-30.json",
            "{\"items\": [{}]}",
            &["end"],
        ),
        ("stop-sessions", "work/sessions.json", "[]", &["end"]),
        (
            "stop-plan",
            "day/plan-2026-11-30.json",
            "{\"schedule\": 5}",
            &["next"],
        ),
    ] {
        let home = day_home(id, rel, text);
        for command in commands {
            let args = ["day", command];
            let code = if *command == "log" { 1 } else { 2 };
            assert_recorded_named_stop(&home, &args, code, rel, id);
        }
    }
}

fn day_end_receipt(home: &Home, mut out: Observed) -> serde_json::Value {
    let path = "day/work-2026-11-30.json";
    let work = std::fs::read_to_string(home.data.join(path)).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&work).unwrap();
    let updated = parsed["end"]["pm"]["updated_at"].as_str().unwrap();
    let stamp = chrono::DateTime::parse_from_str(updated, "%Y-%m-%dT%H:%M%:z").unwrap();
    assert_eq!(stamp.offset().local_minus_utc(), 0, "{updated}");
    assert!(
        (chrono::Utc::now().timestamp() - stamp.timestamp()).abs() < 120,
        "{updated}"
    );
    let saved = format!("\"updated_at\": \"{updated}\"");
    assert_eq!(work.matches(&saved).count(), 1);
    let bytes = work.replace(&saved, "\"updated_at\": \"<mtime>\"");
    let entry = out
        .files
        .iter_mut()
        .find(|entry| entry.starts_with("day/work-2026-11-30.json "))
        .unwrap();
    *entry = file_line(path, portable(bytes, &home.aliases).as_bytes());
    oracle::result(&out)
}

fn assert_day_end(home: &Home, label: &str) {
    let args = ["day", "end"];
    let seen = |side| day_end_receipt(home, observe(home, &args, &side));
    let key = format!("end/{}", oracle::next_case());
    let expected = oracle::answer(
        &key,
        serde_json::json!([oracle::start(home, &args), label]),
        || {
            let python = seen(Side::Python);
            assert_eq!(seen(Side::Console), python, "{label}");
            python
        },
    );
    assert_eq!(seen(Side::Native), expected, "{label}");
}

/// Shapes the app does not write that Python reads: the same answer here.
fn day_commands_read_odd_files_as_python_does() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text, commands) in [
        (
            "odd-note-time",
            "work/evidence.jsonl",
            "{\"title\": \"a\", \"at\": \"yesterday\"}\n",
            DAY,
        ),
        (
            "odd-note-tags",
            "work/evidence.jsonl",
            "{\"title\": \"a\", \"tags\": \"design\"}\n",
            DAY,
        ),
        (
            "odd-links",
            "work/tasks.yaml",
            "tasks: [{id: t1, title: a, status: todo, links: 5}]\n",
            DAY,
        ),
        ("odd-sessions", "work/sessions.json", "{}", DAY),
        (
            "odd-sessions-empty",
            "work/sessions.json",
            "{\"sessions\": []}",
            DAY,
        ),
    ] {
        let home = day_home(id, rel, text);
        for command in commands {
            if *command == "end" {
                assert_day_end(&home, id);
            } else {
                assert!(assert_same(&home, &["day", command], true, id));
            }
        }
    }
}

/// Python answers without reading the damaged file, so the command goes to it:
/// a ladder or level that is unknown, and `day next` in a meeting.
fn day_commands_leave_to_python_what_it_may_not_read() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text) in [
        ("unrated-goal", "goals.yaml", "long_term: [text]\n"),
        ("unrated-note", "work/evidence.jsonl", "{\"tags\": [{}]}\n"),
    ] {
        for level in ["target_level: nope\n", "ladder: nope\n"] {
            let settings = format!("timezone: Etc/UTC\n{level}");
            let home = prepare_setup(&Setup {
                id,
                cli: &[],
                files: Box::leak(Box::new([
                    (".plaintext", ""),
                    ("settings.yaml", Box::leak(settings.into_boxed_str())),
                    (rel, text),
                ])),
            });
            for command in ["next", "plan"] {
                assert!(!assert_same(&home, &["day", command], false, id));
            }
        }
    }
    let home = day_home(
        "meeting-next",
        "day/calendars.yaml",
        "calendars: [{kind: ics, path: ~/sample.ics}]\n",
    );
    let snap = home._dir.path().join("snap");
    std::fs::write(snap.join("data/work/evidence.jsonl"), "{\"tags\": [{}]}\n").unwrap();
    std::fs::write(
        snap.join("home/sample.ics"),
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:synthetic\nBEGIN:VEVENT\nUID:m1\n\
         DTSTART:20261130T093000Z\nDTEND:20261130T103000Z\nSUMMARY:Synthetic sync\n\
         END:VEVENT\nEND:VCALENDAR\n",
    )
    .unwrap();
    assert!(!assert_same(&home, &["day", "next"], false, "meeting"));
}

/// `day start` and `day run`: a search start that is no date counts as none,
/// an empty queue holds no goal, and any other queue that is not a list stops.
fn day_start_and_run_read_the_search_and_the_queue_as_python_does() {
    strict("2026-11-30T10:00:00");
    for (id, rel, text) in [
        ("search-word", "jobs/search.json", "{\"started\": \"soon\"}"),
        (
            "search-compact",
            "jobs/search.json",
            "{\"started\": \"20261101\"}",
        ),
        ("queue-empty-text", "goals.yaml", "queue: \"\"\n"),
        ("queue-empty-map", "goals.yaml", "queue: {}\n"),
    ] {
        let mut home = day_home(id, rel, text);
        day_tools::day_tools(&mut home);
        assert!(assert_same(&home, &["day", "run", "--json"], true, id));
    }
    for (id, text) in [
        ("queue-word", "queue: soon\n"),
        ("queue-number", "queue: 0\n"),
        ("queue-items", "queue: [1]\n"),
    ] {
        let home = day_home(id, "goals.yaml", text);
        for command in ["run", "start"] {
            assert_recorded_named_stop(&home, &["day", command], 2, "goals.yaml", id);
        }
    }
}

#[test]
fn an_empty_home_is_served_at_every_clock_and_other_homes_are_refused() {
    day_commands_name_a_file_python_stops_on();
    day_commands_read_odd_files_as_python_does();
    day_commands_leave_to_python_what_it_may_not_read();
    day_start_and_run_read_the_search_and_the_queue_as_python_does();
    the_used_home_is_served();
    unreadable_session_records_are_refused();
    session_identities_are_checked();
    carried_questions_are_checked_oldest_first();
    broken_files_python_reads_are_refused();
    broken_records_behind_a_goal_are_refused();
    damaged_records_of_the_focus_family_are_refused();
    shapes_python_reads_are_served();
    good_records_behind_a_goal_are_served();
    damaged_send_marks_stop_before_the_day_log_is_saved();
    damaged_shown_draft_stops_before_the_day_log_is_saved();
    send_stops_before_writing_when_a_lock_is_blocked();
    send_compares_owner_content_checks_and_unlinked_refs();
    send_uses_the_draft_built_from_saved_results();
    send_rates_the_saved_level_without_project_priority();
    a_remote_calendar_with_extra_dates_matches_python();
    plugin_grant_shows_focus_and_plan_titles();
    // Monday inside work hours, before them, after them, a few seconds
    // before the end, a Saturday and a Sunday (the next and previous
    // workdays move), and a pin with no seconds.
    for now in [
        "2026-11-30T10:00:00",
        "2026-12-02T08:00:00",
        "2026-12-02T18:00:00",
        "2026-12-02T17:29:30",
        "2026-12-02T10:00:30",
        "2026-12-05T12:00:00",
        "2026-12-06T12:00:00",
        "2026-12-04T11:15",
    ] {
        strict(now);
        served_everywhere("rust28c-empty", &[]);
    }

    strict("2026-11-30T10:00:00");
    // A second run keeps today's plan, log and shown draft.
    served_everywhere("rust28c-after-focus", &[&["work", "focus"]]);
    served_everywhere("rust28c-after-grade", &[&["day", "pm-grade"]]);
    served_everywhere(
        "rust28c-after-email-draft",
        &[&["day", "send", "--via", "email"]],
    );

    // Sending and any career data go to Python; plain free text and a
    // Slack channel are served since rust-29g.
    let home = prepare_setup(&Setup {
        id: "rust28c-send",
        cli: &[],
        files: &[],
    });
    assert_same(
        &home,
        &["day", "send", "--yes"],
        true,
        "missing Slack destination",
    );
    assert!(assert_same(
        &home,
        &["day", "send", "--text", "Shipped a synthetic change."],
        true,
        "rust28c-send"
    ));
    let home = prepare_setup(&Setup {
        id: "rust28c-settings",
        cli: &[],
        files: &[("settings.yaml", "pm_slack: '#synthetic'\n")],
    });
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust28c-settings"));
    }
    let home = prepare_setup(&Setup {
        id: "rust28c-note",
        cli: &[&["work", "note", "Synthetic note for a parity case."]],
        files: &[],
    });
    for args in FORMS {
        assert_same(&home, args, true, "rust28c-note");
    }
    let populated = prepare_setup(&Setup {
        id: "rust28c-populated-grade",
        cli: &[&["work", "note", "Synthetic design evidence"]],
        files: &[
            ("day/calendars.yaml", "calendars: []\n"),
            (
                "work/projects.yaml",
                "projects: {synthetic: {title: Synthetic, sources: [], tasks: [t1]}}\n",
            ),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: Synthetic design, status: open, estimate_h: 1}]\n",
            ),
        ],
    });
    for args in [
        &["day", "pm-grade", "--json"][..],
        &["day", "pm-grade", "--record"],
    ] {
        assert_same(&populated, args, true, "grade a populated day");
    }
    let edited = prepare_setup(&Setup {
        id: "rust28c-edited-pm-draft",
        cli: &[],
        files: &[(
            "day/pm-2026-11-30.md",
            "Today:\n- Shipped a synthetic fix.\n",
        )],
    });
    for args in [
        &["day", "send", "--via", "email"][..],
        &["day", "send", "--via", "slack"],
        &["day", "pm-grade", "--json"],
    ] {
        assert_same(&edited, args, true, "saved PM draft");
    }

    // Different offsets on the same day still refer to the same instant.
    strict("2026-11-30T10:00:00+05:00");
    let home = prepare_setup(&Setup {
        id: "rust28c-offset",
        cli: &[],
        files: &[],
    });
    assert_same(&home, &["work", "focus"], true, "rust28c-offset");
    strict("2026-11-30T00:01:00+14:00");
    let different_day = prepare_setup(&Setup {
        id: "rust28c-other-day",
        cli: &[],
        files: &[],
    });
    assert_refused(&different_day, &["work", "focus"], "rust28c-other-day");

    a_line_separator_splits_graded_lines();
    a_home_with_tasks_is_served_for_work_focus();
    strict("2026-11-30T10:00:00");
    let sources = prepare_setup(&Setup {
        id: "focus-stale-source-order",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"), ("work/tasks.yaml", TASKS), (
            "work/projects.yaml",
            "projects:
  alpha:
    title: Synthetic source project
    tasks: []
    stale_after_days: 7
    sources:
    - {kind: memory, ref: first.md}
    - {kind: url, ref: 'https://example.com/old', reference: false, checked_at: '2026-11-01T10:00:00+00:00'}
    - {kind: memory, ref: next.md}
    - {kind: memory, ref: fourth.md, checked_at: '2026-11-08T20:00:00+00:00'}
    - {kind: memory, ref: fresh.md, checked_at: '2026-11-29T10:00:00+00:00'}
    - {kind: url, ref: 'https://example.com/reference', reference: true}
",
        )],
    });
    for args in [&["day", "next"][..], &["work", "focus"][..]] {
        let (want, _) = compare_live(&sources, args, true, "stale source warnings");
        let lines = want.stdout.lines().collect::<Vec<_>>();
        assert!(lines[0].contains("first.md (never checked"));
        assert!(lines[1].contains("next.md (never checked"));
        assert!(lines[2].contains("example.com/old"));
        assert_eq!(lines[3], "stale: 1 more (careerbrew work project list)");
        assert!(!want.stdout.contains("fresh.md"));
    }
    let permitted = prepare_setup(&Setup {
        id: "rust28c-business-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/tasks.yaml",
                "tasks: [{id: item, title: Synthetic task, status: open, estimate_h: 1}]\n",
            ),
            (
                "day/pm-2026-11-30.md",
                "Today:\n- Shipped a synthetic fix.\n",
            ),
        ],
    });
    for args in [
        &["work", "focus"][..],
        &["day", "pm-grade", "--json", "--record"],
    ] {
        assert_same(&permitted, args, true, "explicit plugin business grant");
    }
    let plugin_plan = prepare_setup(&Setup {
        id: "rust28c-installed-plugin",
        cli: &[&[
            "plugin",
            "add",
            "tests/fixtures/plugin-1249-rubric-override",
        ]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: p-a, title: Synthetic task, estimate_h: 1}\n",
            ),
        ],
    });
    for args in [
        &["work", "focus"][..],
        &["day", "pm-grade"],
        &["day", "send"],
    ] {
        assert_same(&plugin_plan, args, true, "planner with installed plugin");
    }
    for args in [&["day", "next"], &["day", "plan"]] {
        assert!(assert_same(
            &plugin_plan,
            args,
            true,
            "task planner with installed plugin",
        ));
    }

    strict("2026-11-30T10:00:00");
    let home = prepare_setup(&Setup {
        id: "rust28c-profile",
        cli: &[],
        files: &[(
            "profile.yaml",
            "sensitive: [Today, ladder, mailto, not sent, coverage]\n",
        )],
    });
    for args in FORMS {
        assert_same(&home, args, true, "planner with profile terms");
    }
    assert_same(
        &home,
        &["day", "log", "--show"],
        true,
        "day log with profile terms",
    );
    let task_home = prepare_setup(&Setup {
        id: "rust28c-terms-task-plan",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("profile.yaml", "sensitive: [t001, impact, Right now]\n"),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t001, title: Synthetic refactor, estimate_h: 2}\n",
            ),
        ],
    });
    for args in [&["day", "next"], &["day", "plan"]] {
        assert_same(&task_home, args, true, "task-backed planner with terms");
        assert!(observe(&task_home, args, &Side::Native)
            .stdout
            .contains("[REDACTED]"));
    }
    let focus_home = prepare_setup(&Setup {
        id: "rust28c-terms-task-focus",
        cli: &[],
        files: &[
            ("profile.yaml", "sensitive: [t001, Right now]\n"),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t001, title: Synthetic refactor, estimate_h: 2}\n",
            ),
        ],
    });
    let args = ["work", "focus"];
    assert_same(&focus_home, &args, true, "task-backed focus with terms");
    assert!(observe(&focus_home, &args, &Side::Native)
        .stdout
        .contains("[REDACTED]"));
    let home = prepare_setup(&Setup {
        id: "rust28c-invalid-profile",
        cli: &[],
        files: &[("profile.yaml", "sensitive: true\n")],
    });
    let out = observe(&home, &["day", "send"], &Side::Native);
    assert_eq!(out.code, Some(64));
    assert!(out.stdout.is_empty() && out.events.is_empty());
    assert!(!home.data.join("day").exists());
    saved_focus_and_question_shapes();
    broken_plan_stops_before_subscription();
}

fn saved_focus_and_question_shapes() {
    strict("2026-11-30T10:00:00");
    for (id, plan) in [
        ("null-plan", "null"),
        (
            "unused-carry",
            r#"{"schedule":[{"task":"t001","reason":"planned","carry_over":0}]}"#,
        ),
        (
            "unused-reason",
            r#"{"schedule":[{"task":"removed"},{"task":"t001","reason":"planned"},{"task":"t002"}]}"#,
        ),
        (
            "study-seconds",
            r#"{"schedule":[{"task":"goal:cards","title":"Review","reason":"planned","end":"2026-11-30T11:00:00+00:00"}]}"#,
        ),
        (
            "study-compact",
            r#"{"schedule":[{"task":"goal:cards","title":"Review","reason":"planned","end":"20261130T110000.125Z"}]}"#,
        ),
        (
            "study-fractional-offset",
            r#"{"schedule":[{"task":"goal:cards","title":"Review","reason":"planned","end":"2026-11-30T11:00:00.1+01:00:00.2"}]}"#,
        ),
        (
            "study-bad-end",
            r#"{"schedule":[{"task":"goal:cards","title":"Review","end":"never"}]}"#,
        ),
    ] {
        let home = prepare_setup(&Setup {
            id, cli: &[], files: Box::leak(Box::new([
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
                ("goals.yaml","queue:\n- {id: g, kind: job-search, title: Synthetic, topics: [ai engineering]}\n"),
                ("work/tasks.yaml","tasks:\n- {id: t001, title: First, estimate_h: 0.5}\n- {id: t002, title: Second, estimate_h: 1}\n"),
                ("day/plan-2026-11-30.json", plan),
            ])),
        });
        assert!(assert_same(&home, &["work", "focus"], true, id));
        if id == "study-fractional-offset" {
            // The recorded deadline expired 100 ms ago. This one has 100 ms left.
            restore(&home);
            let open = plan.replace("11:00:00.1+01:00:00.2", "11:00:00.3+01:00:00.2");
            std::fs::write(home.data.join("day/plan-2026-11-30.json"), open).unwrap();
            let focus = observe_current(&home, &["work", "focus"], &Side::Native);
            assert_eq!(focus.code, Some(0), "{focus:?}");
            assert!(
                focus.stdout.starts_with("Right now: goal:cards\n"),
                "{focus:?}"
            );
        }
    }
    let home = prepare_setup(&Setup {
        id: "closed-question-surrogate",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-29.json",
                r#"{"questions":[{"id":"q","closed":true,"text":"\ud800"}]}"#,
            ),
        ],
    });
    for args in [&["day", "pm-grade"], &["day", "send"]] {
        assert!(assert_same(
            &home,
            args,
            true,
            "closed question with a lone surrogate"
        ));
    }
}

fn broken_plan_stops_before_subscription() {
    // Inside work hours: after `work_end`, `work focus` reads no plan (#815).
    strict("2026-11-30T16:00:00");
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut home = prepare_setup(&Setup {
        id: "late-plan-validation",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nwork_end: '17:00'\n",
            ),
            (
                "day/calendars.yaml",
                "calendars: [{kind: ics, url: 'env:SYNTHETIC_ICS'}]\n",
            ),
            (
                "work/tasks.yaml",
                "tasks: [{id: t002, title: Second, estimate_h: 0.5}]\n",
            ),
        ],
    });
    with_env(
        &mut home,
        "SYNTHETIC_ICS",
        &format!("http://{}/calendar.ics", listener.local_addr().unwrap()),
    );
    let rel = "day/plan-2026-11-30.json";
    let args = &["work", "focus"];
    for (key, plan) in [
        (
            "task",
            r#"{"schedule":[{"title":"Second","reason":"planned"}]}"#,
        ),
        (
            "reason",
            r#"{"schedule":[{"task":"t002","title":"Second"}]}"#,
        ),
    ] {
        restore(&home);
        std::fs::write(home.data.join(rel), plan).unwrap();
        assert_damage(&home,args,&format!("error: {rel}, item 1, key {key}: invalid {key} (fix: restore it from a backup). Nothing was changed."));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    std::fs::write(
        home.data.join(rel),
        r#"{"schedule":[{"task":"t002","title":"Second","reason":"planned"}]}"#,
    )
    .unwrap();
    let requests = subscribe(
        &mut home,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n".to_owned(),
    );
    assert_eq!(observe_current(&home, args, &Side::Native).code, Some(0));
    let request = requests
        .try_recv()
        .expect("valid plan must fetch the subscription");
    assert!(
        request.starts_with("GET /calendar.ics HTTP/"),
        "{request:?}"
    );
}

/// A synthetic task list: a tagged task, untagged ones the ladder reads by
/// title, due dates near, far and past, a task too big for one day, one
/// that never fits, a done task, and legacy values that fall back.
const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  competencies: [delivery]
  due: '2026-12-01'
  status: open
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  competencies: []
  status: open
- id: t003
  title: Mentor a synthetic teammate on code review
  impact: 3
  estimate_h: 0.5
  status: open
- id: t004
  title: Migrate the synthetic queue
  impact: 4
  urgency: 4
  estimate_h: 6
  due: '2026-12-20'
  status: open
- id: t005
  title: Rewrite the synthetic monolith
  impact: 2
  estimate_h: 40
  status: open
- id: t006
  title: Finished synthetic chore
  impact: 3
  estimate_h: 1
  status: done
- id: t007
  title: Old synthetic task with a bad estimate
  estimate_h: -3
  due: '2026-11-01'
- id: t008
  title: Small synthetic fix
  impact: 2
  urgency: 5
  estimate_h: 0.25
  competencies: [quality, nosuch]
  status: open
";

/// Called from the one test above: `strict` sets the clock for the whole
/// test binary.
fn a_home_with_tasks_is_served_for_work_focus() {
    late_focus_uses_the_plan_before_an_evening_meeting();
    // Monday in work hours, near the end, after them, before them, a
    // Saturday, and a Friday (the week runs past the weekend).
    for now in [
        "2026-11-30T10:00:00",
        "2026-11-30T16:50:00",
        "2026-11-30T18:00:00",
        "2026-11-30T07:30:00",
        "2026-12-05T12:00:00",
        "2026-12-04T09:20",
    ] {
        strict(now);
        let home = prepare_setup(&Setup {
            id: "rust28c-tasks",
            cli: &[],
            files: &[("work/tasks.yaml", TASKS)],
        });
        assert!(assert_same(
            &home,
            &["work", "focus"],
            true,
            "rust28c-tasks"
        ));
    }

    strict("2026-11-30T10:00:00");
    // A second run reads the plan the first one kept.
    let home = prepare_setup(&Setup {
        id: "rust28c-tasks-kept",
        cli: &[&["work", "focus"]],
        files: &[("work/tasks.yaml", TASKS)],
    });
    assert!(assert_same(
        &home,
        &["work", "focus"],
        true,
        "rust28c-tasks-kept"
    ));
    // A title with a word a content check reads ("estimate") is served for the
    // PM grade and send too (#3071).
    for args in &FORMS[1..] {
        assert!(assert_same(&home, args, true, "rust28c-tasks-kept"));
    }

    // A saved timestamp adds no date urgency, but the task stays in focus.
    let home = prepare_setup(&Setup {
        id: "rust28c-tasks-datetime-due",
        cli: &[],
        files: &[(
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  title: Synthetic\n  due: 2026-12-01 10:00\n",
        )],
    });
    let focus = observe(&home, &["work", "focus"], &Side::Native);
    assert_eq!(focus.code, Some(0), "{focus:?}");
    assert!(focus.stdout.starts_with("Right now: t001\n"), "{focus:?}");

    let id = "rust28c-tasks-null-competencies";
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[(
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  title: Synthetic\n  competencies:\n",
        )],
    });
    assert_refused(&home, &["work", "focus"], id);

    a_home_with_tasks_is_served_for_the_pm_grade_and_send();
    the_owner_terminal_is_served_for_the_pm_grade();
    strict("2026-11-30T12:00:00");
    let home = prepare_setup(&Setup {
        id: "rust28c-812-urgent",
        cli: &[],
        files: &[
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t001, title: Synthetic refactor, estimate_h: 2}\n- {id: t002, title: Synthetic reply, estimate_h: 0.5, due: '2026-11-30'}\n",
            ),
            (
                "day/plan-2026-11-30.json",
                r#"{"schedule":[{"task":"t001","reason":"impact 3"}]}"#,
            ),
        ],
    });
    for args in [&["day", "next"], &["work", "focus"]] {
        assert!(assert_same(&home, args, true, "rust28c-812-urgent"));
    }
}

fn late_focus_uses_the_plan_before_an_evening_meeting() {
    strict("2026-11-30T18:00:00");
    const PLAN: &str = r#"{"schedule":[{"task":"goal:cards","title":"Review","reason":"planned","end":"2026-11-30T18:30:00+00:00"},{"task":"t002","title":"Second","reason":"planned"}]}"#;
    let mut home = prepare_setup(&Setup {
        id: "focus-evening-meeting",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nwork_end: '17:00'\n"),
            ("work/tasks.yaml", "tasks:\n- {id: t001, title: First, estimate_h: 0.5}\n- {id: t002, title: Second, estimate_h: 0.5}\n"),
            ("day/plan-2026-11-30.json", PLAN),
            ("day/calendars.yaml", "calendars: [{kind: ics, url: 'env:SYNTHETIC_ICS'}]\n"),
        ],
    });
    let body = "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:synthetic\nBEGIN:VEVENT\nUID:m1\nDTSTART:20261130T190000Z\nDTEND:20261130T200000Z\nSUMMARY:Synthetic sync\nEND:VEVENT\nEND:VCALENDAR\n".replace('\n',"\r\n");
    subscribe(&mut home, body.clone());
    let args = &["work", "focus"];
    let mut reply = oracle::answer(
        "calendar/evening-study",
        serde_json::json!([oracle::start(&home, args), body]),
        || oracle::result(&common::compare_live(&home, args, true, "evening study").0),
    );
    // #815: the saved plan stays intact after work, with no next task.
    reply["stdout"] = reply["stdout"]
        .as_str()
        .unwrap()
        .replacen("Right now: t002", "Right now: see the web app", 1)
        .into();
    let result = observe(&home, args, &Side::Native);
    assert_eq!(oracle::result(&result), reply);
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(
        result.stdout.starts_with("Right now: see the web app\n"),
        "{result:?}"
    );
    assert_eq!(
        std::fs::read_to_string(home.data.join("day/plan-2026-11-30.json")).unwrap(),
        PLAN
    );
}

fn plugin_grant_shows_focus_and_plan_titles() {
    strict("2026-11-30T10:00:00");
    let restricted = prepare_setup(&Setup {
        id: "project-url-policy",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-policy-1249"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("work/projects.yaml", "projects:\n  demo:\n    sources:\n    - {kind: url, ref: 'https://portal.example.com/app'}\n    - {kind: url, ref: 'https://jira.example.com/item'}\n"),
        ],
    });
    let (got, _) = compare_live(&restricted, &["day", "next"], true, "US-50 host policy");
    assert!(got.stdout.contains("jira.example.com/item"));
    assert!(!got.stdout.contains("portal.example.com/app"));
    let home = prepare_setup(&Setup {
        id: "focus-plan-business",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: working on a synthetic task, status: open, estimate_h: 1}]\n",
            ),
        ],
    });
    for args in [&["work", "focus"], &["day", "plan"], &["day", "next"]] {
        assert!(assert_same(
            &home,
            args,
            true,
            "focus or plan with a business grant"
        ));
    }
    let plan = observe(&home, &["day", "plan"], &Side::Native);
    assert!(
        plan.stdout.contains("[REDACTED] on a synthetic task"),
        "{plan:?}"
    );
}

/// A synthetic task list with plain titles: work for today and the next
/// workday, a review last, two overdue tasks, one due on the next
/// workday, a title long enough to be cut, a done task, and a task that
/// never fits.
const DAY_TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  competencies: [delivery]
  due: '2026-12-01'
  status: open
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  status: open
- id: t003
  title: Review the synthetic teammate's change
  impact: 3
  estimate_h: 0.5
  status: open
- id: t004
  title: Migrate the synthetic queue
  impact: 4
  urgency: 4
  estimate_h: 6
  due: '2026-12-20'
  status: open
- id: t005
  title: Rewrite the synthetic monolith and the long tail of every synthetic helper module for
  impact: 2
  estimate_h: 40
  status: open
- id: t006
  title: Finished synthetic chore
  status: done
- id: t007
  title: Overdue synthetic cleanup
  due: '2026-11-01'
- id: t008
  title: Small synthetic fix
  impact: 2
  urgency: 5
  estimate_h: 0.25
  competencies: [quality, nosuch]
  status: open
- id: t009
  title: Mentor a synthetic newcomer
  estimate_h: 1
  due: '2026-11-20'
";

/// The PM grade and send forms that never record evidence.
const DAY_FORMS: &[&[&str]] = &[
    &["day", "pm-grade"],
    &["day", "pm-grade", "--json"],
    &["day", "send"],
    &["day", "send", "--via", "slack"],
    &["day", "send", "--via", "email"],
];

/// Called from the one test above. On a terminal `day pm-grade` also shows
/// the graded lines and hints, in both forms and when it records them.
fn the_owner_terminal_is_served_for_the_pm_grade() {
    strict("2026-11-30T10:00:00");
    let tasks: &[(&str, &str)] = &[("work/tasks.yaml", DAY_TASKS)];
    for (id, files) in [("rust28c-tty-empty", &[][..]), ("rust28c-tty-tasks", tasks)] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in FORMS.iter().filter(|a| a[1] == "pm-grade") {
            assert_same_tty(&home, args, id);
        }
    }
    // Extra knowledge can add ladders: Python reads it.
    let mut home = prepare_setup(&Setup {
        id: "rust28c-tty-knowledge",
        cli: &[],
        files: &[],
    });
    with_env(
        &mut home,
        "CAREERBREW_EXTRA_KNOWLEDGE",
        "/nonexistent-synthetic",
    );
    native_tty_refusal(&home, &["day", "pm-grade"], "extra knowledge");

    // The selected team's level applies to the base ladder in both views.
    let home = prepare_setup(&Setup {
        id: "rust28c-tty-team",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-1249-team"],
            &["work", "note", "Synthetic team design evidence"],
        ],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nselected_team: sample\n",
            ),
            ("work/tasks.yaml", DAY_TASKS),
        ],
    });
    let args = &["day", "pm-grade", "--json", "--record"];
    assert_same_tty(&home, args, "team defaults on the terminal");
    assert_same(&home, args, true, "team defaults through a pipe");
}

/// Called from the one test above: `strict` sets the clock for the whole
/// test binary.
fn a_home_with_tasks_is_served_for_the_pm_grade_and_send() {
    // Monday in work hours, near the end, after them, before them, a
    // Wednesday, a Friday (the next workday is Monday) and a Saturday.
    for now in [
        "2026-11-30T10:00:00",
        "2026-11-30T16:50:00",
        "2026-11-30T18:00:00",
        "2026-11-30T07:30:00",
        "2026-12-02T10:00:00",
        "2026-12-04T09:20",
        "2026-12-05T12:00:00",
    ] {
        strict(now);
        let home = prepare_setup(&Setup {
            id: "rust28c-day",
            cli: &[],
            files: &[("work/tasks.yaml", DAY_TASKS)],
        });
        assert_same(&home, &["day", "log", "--show"], true, "today with tasks");
        for args in DAY_FORMS {
            assert!(assert_same(&home, args, true, "rust28c-day"));
        }
        // Recording the graded lines as evidence is served since rust-29g.
        assert!(assert_same(
            &home,
            &["day", "pm-grade", "--record"],
            true,
            "rust28c-day"
        ));
    }

    strict("2026-11-30T10:00:00");
    // A second run keeps today's plan, log and shown draft.
    let home = prepare_setup(&Setup {
        id: "rust28c-day-kept",
        cli: &[&["day", "pm-grade"]],
        files: &[("work/tasks.yaml", DAY_TASKS)],
    });
    for args in DAY_FORMS {
        assert!(assert_same(&home, args, true, "rust28c-day-kept"));
    }

    // A real title or a link is drafted too (#3071).
    const SERVED: &[(&str, &[(&str, &str)])] = &[
        (
            "rust28c-day-digit",
            &[(
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Fix the synthetic PROJ-12 bug\n",
            )],
        ),
        (
            "rust28c-day-links",
            &[(
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic work\n  links: ['https://example.com/a']\n",
            )],
        ),
        (
            "rust28c-day-no-action",
            &[(
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: No action needed on synthetic\n",
            )],
        ),
    ];
    for &(id, files) in SERVED {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in DAY_FORMS {
            let code = observe(&home, args, &Side::Native).code;
            assert_ne!(code, Some(64), "{id}: {args:?}");
        }
    }
}
