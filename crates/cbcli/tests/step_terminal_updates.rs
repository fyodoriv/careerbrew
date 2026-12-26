//! Terminal parity with recorded answers from the pinned Python revision.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;
#[path = "common/terminal_writes.rs"]
mod terminal_writes;
use common::{strict, Home, Observed, Setup, Side};
use std::os::unix::fs::PermissionsExt;

use oracle::prepare_setup;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const EMPTY: Setup = Setup {
    id: "tty-empty",
    cli: &[],
    files: &[(".plaintext", "")],
};
const QUESTIONS: Setup = Setup {
    id: "tty-questions",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("sensitive-terms.txt", "quillstone\n"),
        (
            "day/work-2026-11-20.json",
            r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q-quillstone","step":"/careerbrew","text":"review quillstone today?","options":["now","later"],"pick":"now","createdAt":"2026-11-20T08:00:00+00:00","recheck":"https://example.com/review","source":"agent","closed":"","closedAt":""}]}"#,
        ),
    ],
};
const CLOSE: &[&str] = &["day", "question", "close", "q-quillstone"];
const RECHECK: &[&str] = &["day", "question", "recheck"];
const ADD: &[&str] = &[
    "work",
    "team",
    "add",
    "Quillstone Sample",
    "--chat",
    "U0SAMPLE",
];
const PAIR: &[&str] = &["pair", "init"];

#[test]
fn terminal_questions_and_team_match_python() {
    strict(NOW);
    let home = prepare_setup(&QUESTIONS);
    for args in [CLOSE, RECHECK, ADD] {
        terminal::assert_same_tty(&home, args, args[2]);
        let result = common::native_terminal(&home, args);
        assert_eq!(result.code, Some(0));
        assert!(result.stdout.contains("[REDACTED]"), "{args:?}");
        assert!(!result.stdout.to_lowercase().contains("quillstone"));
    }
    let empty = prepare_setup(&EMPTY);
    terminal::assert_same_tty(&empty, CLOSE, "missing question");
    terminal::assert_same_tty(&empty, ADD, "visible name");
    let existing = prepare_setup(&Setup {
        id: "tty-team-existing",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/team.yaml", "team:\n- name: Quillstone Sample\n"),
        ],
    });
    terminal::assert_same_tty(
        &existing,
        &[
            "work",
            "team",
            "add",
            "quillstone sample",
            "--login",
            "demo",
        ],
        "preserve the saved name",
    );
    let json = ["day", "question", "recheck", "--json"];
    terminal::assert_same_tty(&empty, &json, "empty recheck JSON");
    terminal::assert_same_tty(&home, &json, "owner JSON keeps stored key order");
    assert!(common::native_terminal(&home, &json)
        .stdout
        .contains("review quillstone today?"));
}

#[test]
fn day_results_shows_titles_with_minute_precision_timestamps() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "results-minute-timestamps",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "day/2026-11-20.jsonl",
                concat!(
                    r#"{"kind":"pr","id":"later","title":"Later","at":"2026-11-20T10:10+00:00"}"#,
                    "\n",
                    r#"{"kind":"pr","id":"earlier","title":"Earlier","at":"2026-11-20T08:30Z"}"#,
                    "\n",
                ),
            ),
        ],
    });
    let args = ["day", "results", "--show"];
    terminal::assert_same_tty(&home, &args, "minute precision result clocks");
    let report = common::native_terminal(&home, &args);
    assert!(
        report
            .stdout
            .contains("- 08:30 [pr] Earlier\n- 10:10 [pr] Later"),
        "{}",
        report.stdout,
    );
}

#[test]
fn day_results_orders_the_first_occurrence_of_an_ambiguous_local_time() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "results-repeated-hour",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/New_York\n"),
            (
                "day/2026-11-01.jsonl",
                concat!(
                    r#"{"kind":"note","id":"second","title":"Second occurrence\nMore detail","at":"2026-11-01 01:05:00-0500"}"#,
                    "\n",
                    r#"{"kind":"note","id":"first","title":"First occurrence","at":"2026-11-01T01:30:00"}"#,
                    "\n",
                ),
            ),
        ],
    });
    let args = ["day", "results", "--show", "--date", "2026-11-01"];
    terminal::assert_same_tty(&home, &args, "repeated local hour");
    assert!(common::native_terminal(&home, &args).stdout.contains(
        "- 01:30 [note] First occurrence\n- 01:05 [note] Second occurrence\nMore detail"
    ));
}

#[test]
fn day_results_keep_gap_wall_time_and_windows_line_endings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "results-gap-and-crlf",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/Toronto\n"),
            (
                "day/2026-03-08.jsonl",
                concat!(
                    r#"{"kind":"note","id":"gap","title":"Synthetic note\r\nSecond line","at":"2026-03-08T02:30:00"}"#,
                    "\n",
                    r#"{"kind":"note","id":"aware","title":"Earlier instant","at":"2026-03-08T07:15:00+00:00"}"#,
                    "\n",
                ),
            ),
        ],
    });
    let args = ["day", "results", "--show", "--date", "2026-03-08"];
    terminal::assert_same_tty(
        &home,
        &args,
        "result with a local gap and a Windows line end",
    );
    let shown = common::native_terminal(&home, &args).stdout;
    let early = shown.find("- 03:15 [note] Earlier instant").unwrap();
    let gap = shown.find("- 02:30 [note] Synthetic note").unwrap();
    assert!(early < gap && shown.contains("Second line"));
}

#[test]
fn day_pm_sent_expands_a_home_relative_file() {
    strict(NOW);
    let mut home = prepare_setup(&EMPTY);
    let snapshot_home = home
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home");
    std::fs::write(
        snapshot_home.join("sent.txt"),
        "Tomorrow\n- Synthetic follow-up\n",
    )
    .unwrap();
    home.oracle_inputs.push(snapshot_home.join("sent.txt"));
    oracle::assert_same(
        &home,
        &["day", "pm-sent", "~/sent.txt"],
        true,
        "home-relative sent PM update",
    );
}

#[test]
fn a_business_reading_plugin_can_show_saved_questions_and_results() {
    strict(NOW);
    const PLUGIN: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]];
    let asks = prepare_setup(&Setup {
        id: "plugin-owner-questions",
        cli: PLUGIN,
        files: QUESTIONS.files,
    });
    let args = ["day", "question", "recheck", "--json"];
    let (out, _) = oracle::compare_live(&asks, &args, true, "plugin-visible questions");
    assert!(out.stdout.contains("review quillstone today?"));

    let results = prepare_setup(&Setup {
        id: "plugin-owner-results",
        cli: PLUGIN,
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "day/2026-11-20.jsonl",
                r#"{"kind":"note","id":"sample","title":"Synthetic result","at":"2026-11-20T08:30:00+00:00"}"#,
            ),
        ],
    });
    let args = ["day", "results", "--show"];
    let (out, _) = oracle::compare_live(&results, &args, true, "plugin-visible results");
    assert!(out.stdout.contains("- 08:30 [note] Synthetic result"));

    let sessions = prepare_setup(&Setup {
        id: "plugin-owner-sessions",
        cli: PLUGIN,
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sessions.json",
                r#"{"sessions":[{"id":"sess-1","project":"synthetic","day":"2026-11-20","started":"2026-11-20T08:30:00+00:00","ended":"","handoff":"Synthetic session"}],"claims":[]}"#,
            ),
        ],
    });
    let args = ["work", "session", "list", "--json"];
    let (out, _) = oracle::compare_live(&sessions, &args, true, "plugin-visible sessions");
    assert!(out.stdout.contains("Synthetic session"));
}

#[test]
fn a_day_row_can_carry_verification_and_extra_fields() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "day-row-extra",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[{"step":"/careerbrew","status":"done","at":"2026-11-20T08:30:00+00:00","verify":"pass","note":{"source":"synthetic"}}],"handled":{}}"#,
            ),
        ],
    });
    for args in [&["day", "check", "--json"][..], &["day", "render"]] {
        oracle::assert_same(&home, args, true, "saved verification and extra fields");
    }
}

#[test]
fn an_interrupted_end_reuses_the_saved_claim() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "interrupted-end",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[],"handled":{},"end":{"at":"2026-11-20T08:30+00:00","by":"owner"}}"#,
            ),
        ],
    });
    for args in [&["day", "end"][..], &["day", "end", "--json"]] {
        let (out, _) = oracle::compare_live(&home, args, true, "interrupted end");
        assert!(out.stdout.contains("already"));
    }
}

#[test]
fn interrupted_end_json_reports_running_loops() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "interrupted-end-with-loops",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[],"handled":{},"end":{"at":"2026-11-20T08:30+00:00","by":"owner"}}"#,
            ),
            (
                "day/loops.json",
                r#"{"passes":[],"inputs":{},"loops":[{"kind":"monitor","id":"synth-monitor","step":"/careerbrew","day":"2026-11-20","started":"2026-11-20T08:10+00:00","stopped":""}]}"#,
            ),
        ],
    });
    let args = ["day", "end", "--json"];
    let (out, _) = oracle::compare_live(&home, &args, true, "interrupt with a running loop");
    assert_eq!(out.code, Some(1));
    let saved: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(saved["loops"]["running"][0]["id"], "synth-monitor");
}

fn checked_pair(home: &Home, side: Side) -> Observed {
    let mut got = match side {
        Side::Native => common::native_terminal(home, PAIR),
        _ => common::observe_tty(home, PAIR, &side),
    };
    assert_eq!(got.code, Some(0));
    let path = home.home.join(".config/careerbrew/pair.key");
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let key = std::fs::read_to_string(path).unwrap();
    let key = key.trim_end();
    assert_eq!(key.len(), 44);
    assert!(got.stdout.lines().last() == Some(key));
    assert_eq!(got.stdout.matches(key).count(), 1);
    got.stdout = got.stdout.replace(key, "<generated>");
    got
}

#[test]
fn terminal_pair_init_matches_only_after_checking_each_generated_key() {
    strict(NOW);
    for role in ["personal", "corporate"] {
        let home = prepare_setup(&EMPTY);
        std::fs::write(
            home._dir.path().join("snap/data/machine.yaml"),
            format!("role: {role}\n"),
        )
        .unwrap();
        let expected = oracle::answer(&format!("pair/{role}"), oracle::start(&home, PAIR), || {
            let python = checked_pair(&home, Side::Python);
            assert_eq!(checked_pair(&home, Side::Console), python);
            oracle::result(&python)
        });
        assert_eq!(oracle::result(&checked_pair(&home, Side::Native)), expected);
    }
}

#[test]
fn absent_pick_does_not_select_an_empty_option() {
    strict(NOW);
    let home = prepare_setup(&QUESTIONS);
    let path = home._dir.path().join("snap/data/day/work-2026-11-20.json");
    let mut day: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    day["questions"][0].as_object_mut().unwrap().remove("pick");
    for options in [vec![""], vec!["", "later"]] {
        day["questions"][0]["options"] = serde_json::json!(options);
        std::fs::write(&path, day.to_string()).unwrap();
        for args in [&["day", "question", "list"][..], RECHECK] {
            terminal::assert_same_tty(&home, args, "absent pick");
            assert!(!common::native_terminal(&home, args)
                .stdout
                .contains("(pick)"));
        }
    }
}

#[test]
fn recheck_refuses_control_text_before_emitting_an_event() {
    strict(NOW);
    let home = prepare_setup(&QUESTIONS);
    let path = home._dir.path().join("snap/data/day/work-2026-11-20.json");
    let mut day: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    day["questions"][0]["text"] = "first\nsecond".into();
    std::fs::write(path, day.to_string()).unwrap();
    common::native_tty_refusal(&home, RECHECK, "control in question");
}

#[test]
fn a_terminal_hint_alone_cannot_send_a_key_to_a_pipe() {
    strict(NOW);
    let mut home = prepare_setup(&EMPTY);
    common::with_env(&mut home, "CAREERBREW_NATIVE_STDOUT_TTY", "1");
    let got = common::observe(&home, PAIR, &Side::Native);
    assert_eq!(got.code, Some(64));
    assert!(got.stdout.is_empty() && got.events.is_empty());
    assert!(!home.home.join(".config/careerbrew/pair.key").exists());
}

#[test]
fn pairing_refuses_a_false_hint_or_only_terminal_input() {
    use std::process::{Command, Stdio};
    strict(NOW);
    let home = prepare_setup(&EMPTY);
    for terminal_output in [true, false] {
        common::restore(&home);
        let (_master, slave) = common::terminal_pair();
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, &home);
        if terminal_output {
            cmd.stdin(Stdio::null())
                .stdout(slave)
                .env("CAREERBREW_NATIVE_STDOUT_TTY", "0");
        } else {
            cmd.stdin(slave).stdout(Stdio::piped());
        }
        let got = cmd.args(PAIR).output().unwrap();
        assert_eq!(got.status.code(), Some(64));
        assert!(got.stdout.is_empty());
        assert!(!home.home.join(".config/careerbrew/pair.key").exists());
        assert!(!home.data.join("logs/events.jsonl").exists());
    }
}

#[test]
fn unknown_policy_role_or_encoding_stops_before_writing() {
    strict(NOW);
    terminal_writes::check_refusals(&QUESTIONS, &[CLOSE, RECHECK, ADD, PAIR]);
}
