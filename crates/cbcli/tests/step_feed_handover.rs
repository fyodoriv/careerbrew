//! Native handover fixtures for a used feed home.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{native_checkout, strict, Setup};
use oracle::{compare_live, prepare_setup};

const USED_FEED: &str = concat!(
    r#"{"id":"demo-existing","at":"2026-11-20T07:00:00Z","source":"chat","title":"Stored example","triage":"fyi","personal":false}"#,
    "\n",
);
const RAW_TICKETS: &str = r#"{
  "tickets": [
    {"key":"DEMO-1","fields":{"summary":"Review the example","updated":"2026-11-20T08:00:00.000+0000","status":{"name":"Open"}}},
    {}
  ]
}"#;
const SESSION: &str = r#"{"timestamp":"2026-11-20T08:25:00Z","message":{"content":[{"type":"tool_use","id":"tool-1","name":"mcp__chat__search"}]}}
{"timestamp":"2026-11-20T08:30:00Z","message":{"content":[{"type":"tool_result","tool_use_id":"tool-1","content":"{\"id\":\"event-1\",\"at\":\"2026-11-20T08:30:00Z\",\"title\":\"Synthetic chat update\"}"}]}}
"#;

#[test]
fn used_feed_imports_and_analyzer_match_python() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "handover-feed-used",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "feed_tool_sources:\n- mcp__tickets__*=tickets\n- mcp__chat__*=chat\n",
            ),
            ("work/feed/events.jsonl", USED_FEED),
            ("input/tickets.json", RAW_TICKETS),
            ("input/session.jsonl", SESSION),
        ],
    });
    native_checkout(&mut home);
    let raw = home.data.join("input/tickets.json");
    let session = home.data.join("input/session.jsonl");
    for (args, expected, label) in [
        (
            &["work", "feed", "add", raw.to_str().unwrap()][..],
            0,
            "raw ticket with one skipped item",
        ),
        (
            &[
                "work",
                "feed",
                "transcript",
                session.to_str().unwrap(),
                "--since",
                "1h",
            ],
            1,
            "mapped transcript with one missing source",
        ),
        (
            &[
                "work",
                "feed",
                "analyze",
                "demo-existing",
                "--json",
                r#"{"summary":"","project":"example","needs_user":false}"#,
            ],
            2,
            "invalid analyzer summary",
        ),
        (
            &[
                "work",
                "feed",
                "analyze",
                "demo-existing",
                "--json",
                r#"{"summary":"Use the example","project":"example","needs_user":true}"#,
            ],
            0,
            "analysis of a stored event",
        ),
    ] {
        let (want, _) = compare_live(&home, args, true, label);
        assert_eq!(want.code, Some(expected), "{label}: {want:?}");
        if args[2] == "add" {
            assert!(want.stdout.contains("added 1 event(s)"));
            assert!(want.stdout.contains("1 skipped"));
        }
        if args[2] == "transcript" {
            assert!(want.stdout.contains("stored 1 new event(s)"));
            assert!(want.stdout.contains("gap  tickets:"));
            assert_eq!(
                want.stdout
                    .lines()
                    .filter(|line| line.starts_with("gap "))
                    .count(),
                1
            );
        }
    }
}

#[test]
fn home_relative_feed_files_match_python() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "handover-feed-home-paths",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "feed_tool_sources: ['mcp__chat__*=chat']\n",
            ),
            (
                "work/feed/events.jsonl",
                r#"{"id":"demo-existing","at":"2026-11-20T07:00:00Z","source":"chat","title":"Stored example","triage":"fyi","links":["https://example.com/demo"]}"#,
            ),
        ],
    });
    native_checkout(&mut home);
    let input = home._dir.path().join("snap/home");
    let event =
        "{\"id\":\"demo-new\",\"at\":\"2026-11-20T08:30:00Z\",\"title\":\"Synthetic update\"}";
    std::fs::write(input.join("events.jsonl"), format!("{event}\r\n")).unwrap();
    std::fs::write(input.join("session.jsonl"), SESSION).unwrap();
    std::fs::write(
        input.join("research.json"),
        r#"[{"url":"https://example.com/demo","summary":"Synthetic route"}]"#,
    )
    .unwrap();
    for (args, expected) in [
        (
            &["work", "feed", "add", "~/events.jsonl"][..],
            "added 1 event(s)",
        ),
        (
            &[
                "work",
                "feed",
                "transcript",
                "~/session.jsonl",
                "--since",
                "1h",
            ],
            "stored 1 new event(s)",
        ),
        (
            &[
                "work",
                "feed",
                "research",
                "demo-existing",
                "~/research.json",
            ],
            "1 link(s) researched",
        ),
    ] {
        let (want, _) = compare_live(&home, args, true, "home-relative feed input");
        assert_eq!(want.code, Some(0));
        assert!(want.stdout.contains(expected), "{want:?}");
    }
}

#[test]
fn explicit_source_without_a_saved_cycle_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "handover-feed-explicit-source",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    native_checkout(&mut home);
    let args = ["work", "feed", "cycle", "--require", "chat", "--json"];
    let (want, _) = compare_live(&home, &args, true, "explicit source, empty batch");
    assert_eq!(want.code, Some(1));
    assert!(
        want.stdout.contains("\"not_stored\": [\"chat\"]"),
        "{want:?}"
    );
}

#[test]
fn research_refuses_duplicate_saved_ids_before_creating_a_lock() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "handover-research-duplicate",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"duplicate","at":"2026-11-20T07:00:00Z"}"#,
                    "\n",
                    r#"{"id":"duplicate","at":"2026-11-20T08:00:00Z"}"#,
                    "\n",
                ),
            ),
            (
                "research.json",
                r#"[{"url":"https://example.com/demo","summary":"Synthetic route"}]"#,
            ),
        ],
    });
    let input = home.data.join("research.json");
    let args = [
        "work",
        "feed",
        "research",
        "duplicate",
        input.to_str().unwrap(),
    ];
    common::assert_refused(&home, &args, "duplicate saved feed ids");
    assert!(!home.data.join("work/feed/.lock").exists());
}

#[test]
fn feed_research_waits_for_the_first_import() {
    use std::process::Stdio;

    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "handover-research-first-import",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/feed/.lock", ""),
            (
                "research.json",
                r#"[{"url":"https://example.com/demo","summary":"Synthetic route"}]"#,
            ),
        ],
    });
    let feed = home.data.join("work/feed");
    let input = home.data.join("research.json");
    let args = [
        "work",
        "feed",
        "research",
        "demo-existing",
        input.to_str().unwrap(),
    ];
    let run = |mut command: std::process::Command| {
        common::restore(&home);
        let lock = careerbrew_vault::lock::acquire_exact(&feed.join(".lock")).unwrap();
        let child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The import owns the feed lock before research starts. Give research
        // a chance to observe the feed before the first events file exists.
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::fs::write(
            feed.join("events.jsonl"),
            r#"{"id":"demo-existing","at":"2026-11-20T07:00:00Z","source":"chat","triage":"fyi","links":["https://example.com/demo"]}"#,
        )
        .unwrap();
        drop(lock);
        common::observation(&home, child.wait_with_output().unwrap())
    };
    let inputs = serde_json::json!([
        oracle::start(&home, &args),
        oracle::portable_args(&home, &args)
    ]);
    let want = oracle::answer("research-waits-for-import", inputs, || {
        let mut python = common::python(&home, &args);
        python.env("CAREERBREW_NATIVE", "off");
        oracle::result(&run(python))
    });
    let mut native = std::process::Command::new(common::BIN);
    native.args(args);
    common::base(&mut native, &home);
    let got = run(native);
    assert_eq!(want["code"], 0, "{want}");
    assert_eq!(oracle::result(&got), want);
}
