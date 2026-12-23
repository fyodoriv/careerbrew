//! A piped command in an ordinary home cannot claim owner input (#1462).
mod common;

use common::{observe, prepare_setup, strict, with_env, Setup, Side};
use std::fs;

#[test]
fn owner_switch_alone_does_not_authorize_writes() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "ordinary",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("goals.yaml", "long_term: []\n"),
            (
                "approvals.json",
                r#"[{"id":"aaaa0001","status":"pending","title":"Synthetic"}]"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    with_env(&mut home, "CAREERBREW_EVENTS", "off");
    let cases: &[(&[&str], i32, &str)] = &[
        (
            &["goals", "set", "Synthetic", "--kind", "learn"],
            1,
            "only you set goals",
        ),
        (
            &["goals", "add-long-term", "Synthetic", "--by", "2028-10-01"],
            1,
            "only you set goals",
        ),
        (
            &["approvals", "decide", "aaaa0001", "approved"],
            1,
            "only you set goals",
        ),
        (
            &["work", "task", "Synthetic", "--source", "user"],
            3,
            "only you add tasks directly",
        ),
        // Device sign-in always goes to Python. No device code reaches a pipe.
        (&["connect", "outlook", "--client-id", "synthetic"], 64, ""),
    ];
    let mut before = Vec::new();
    common::walk(&home.data, &home.data, &mut before);
    before.sort();
    let marker = home.data.with_file_name(".data.careerbrew-test-owner");
    for &(args, code, reason) in cases {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(code), "{args:?}");
        if code == 64 {
            assert!(got.stdout.is_empty());
        } else {
            assert!(got.stdout.contains(reason), "{args:?}");
            assert!(!got.stdout.contains("TEST_OWNER") && !got.stdout.contains("test-owner"));
        }
        assert_eq!(got.files, before, "{args:?}");
        assert!(!marker.exists());
    }
    let args = cases[0].0;
    std::os::unix::fs::symlink(home.data.join(".plaintext"), &marker).unwrap();
    assert_eq!(
        common::observe_current(&home, args, &Side::Native).code,
        Some(1)
    );
    fs::remove_file(&marker).unwrap();
    common::mark_test_owner(&home.data);
    // A real owner edit is delegated to Python.
    assert_eq!(
        common::observe_current(&home, args, &Side::Native).code,
        Some(64)
    );
}

const QUESTION: Setup = Setup {
    id: "owner-answer",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("work/tasks.yaml", "tasks:\n- {id: t1, title: Review}\n"),
        (
            "day/inbox.json",
            r#"{"items":[{"id":"q1","type":"question","kind":"competency","status":"open","data":{"task":"t1"}}]}"#,
        ),
    ],
};
const ANSWER: &[&str] = &["day", "answer", "q1", "delivery"];

#[test]
fn a_closed_stdin_cannot_answer_an_owner_question() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&QUESTION);
    let mut before = Vec::new();
    common::walk(&home.data, &home.data, &mut before);
    before.sort();
    for attempt in ["no switch", "unmarked home"] {
        if attempt == "unmarked home" {
            with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
        }
        // Command::output closes stdin. Run both sides before comparing.
        let py = observe(&home, ANSWER, &Side::Python);
        let rs = observe(&home, ANSWER, &Side::Native);
        assert_eq!((py.code, rs.code), (Some(1), Some(1)), "{attempt}");
        for result in [py, rs, observe(&home, ANSWER, &Side::Console)] {
            assert_eq!(result.code, Some(1));
            assert_eq!(
                result.stdout,
                "only you answer questions: use your own terminal or the web inbox\n"
            );
            assert_eq!(result.files, before);
            assert!(!result
                .events
                .iter()
                .any(|row| row.contains("day.inbox.answer")));
        }
    }
}

fn check_saved_answer(home: &common::Home, result: &common::Observed) {
    assert_eq!(result.code, Some(0), "{}", result.stdout);
    assert_eq!(result.stdout.trim(), "q1 answered");
    let inbox: serde_json::Value =
        serde_json::from_slice(&fs::read(home.data.join("day/inbox.json")).unwrap()).unwrap();
    assert_eq!(inbox["items"][0]["status"], "answered");
    let tasks = fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap();
    assert!(tasks.contains("delivery"));
    assert_eq!(
        result
            .events
            .iter()
            .filter(|row| row.contains("day.inbox.answer"))
            .count(),
        1
    );
}

#[test]
fn the_terminal_and_web_owner_can_still_answer_once() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&QUESTION);
    common::native_checkout(&mut home);
    // The native task editor requires the block form written by safe_dump.
    // Keep the compact form in the unattended case that used to fall back.
    fs::write(
        home._dir.path().join("snap/data/work/tasks.yaml"),
        "tasks:\n- id: t1\n  title: Review\n",
    )
    .unwrap();
    let closed = observe(&home, ANSWER, &Side::Native);
    assert_eq!(closed.code, Some(1));
    assert!(!closed
        .events
        .iter()
        .any(|row| row.contains("day.inbox.answer")));
    for side in [Side::Python, Side::Native, Side::Console] {
        let result = common::observe_tty(&home, ANSWER, &side);
        check_saved_answer(&home, &result);
    }

    // The web action enters cli.main with owner authority and no terminal.
    common::restore(&home);
    let mut cmd = std::process::Command::new(common::repo().join(".venv/bin/python"));
    common::base(&mut cmd, &home);
    let output = cmd
        .args([
            "-c",
            r#"
from careerbrew import actions
result = actions.run("day.answer", {"id": "q1", "text": "delivery"})
print(result["output"])
raise SystemExit(result["exit"])
"#,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    check_saved_answer(&home, &common::observation(&home, output));
}
