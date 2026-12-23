//! Native handover fixtures for a used feed home.
mod common;

use common::{compare_live, native_checkout, prepare_setup, strict, Setup};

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
