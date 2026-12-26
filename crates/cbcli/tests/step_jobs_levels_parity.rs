//! `jobs levels <company>` compared with Python. Both sides read one recorded
//! levels.fyi reply, so neither uses the network. Synthetic data only.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};
use serde_json::{json, Value};

const PLAIN: (&str, &str) = (".plaintext", "");

fn home(files: &'static [(&'static str, &'static str)], result: &Value) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "levels-parity",
        cli: &[],
        files,
    });
    let replies = home._dir.path().join("replies");
    let folder = replies.join("mcp.levels.fyi");
    std::fs::create_dir_all(&folder).unwrap();
    let message = json!({"jsonrpc": "2.0", "id": 1, "result": result});
    std::fs::write(
        folder.join("get-salaries-by-company-level.sse"),
        format!("event: message\ndata: {message}\n\n"),
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        replies.to_str().unwrap(),
    );
    with_env(&mut home, "LEVELS_TOKEN", "synthetic-levels-token");
    fake_tools(&mut home, &[("security", "exit 44")]);
    home
}

fn content(reply: &Value) -> Value {
    json!({"content": [{"type": "text", "text": reply.to_string()}]})
}

fn reply() -> Value {
    content(
        &json!({"companies": [{"companySlug": "example-co", "levels": [
            {"level": "L4", "secondaryLevelName": "Senior", "medianTotalCompensation": 212000},
            {"level": null, "secondaryLevelName": 0, "medianTotalCompensation": -1500.5},
        ]}]}),
    )
}

/// `--no-cache`: a cache entry holds the wall clock, which no record repeats.
const ARGS: [&str; 7] = [
    "jobs",
    "levels",
    "Example Co",
    "Old Co",
    "--no-cache",
    "--token",
    "env:LEVELS_TOKEN",
];

fn same(files: &'static [(&'static str, &'static str)], result: &Value, label: &str) {
    assert_same(&home(files, result), &ARGS, true, label);
}

#[test]
fn a_saved_file_that_holds_nothing_counts_as_empty() {
    same(&[PLAIN, ("jobs/pay-bands.json", "[]")], &reply(), "a list");
    same(&[PLAIN, ("jobs/pay-bands.json", "null")], &reply(), "null");
}

#[test]
fn an_old_row_with_no_place_is_shown_after_the_lookup() {
    same(
        &[
            PLAIN,
            (
                "jobs/pay-bands.json",
                r#"{"old-co":{"levels":[{"level":"1","median":2000000000000000}]}}"#,
            ),
        ],
        &reply(),
        "old row",
    );
}

#[test]
fn an_empty_result_is_an_error() {
    same(&[PLAIN], &Value::Null, "null result");
    same(&[PLAIN], &json!({"isError": 1}), "isError 1");
}

#[test]
fn a_missing_token_is_logged() {
    let home = home(&[PLAIN], &reply());
    assert_same(&home, &["jobs", "levels", "Example Co"], true, "no token");
}

/// A lone surrogate and a number too large, which Python reads and keeps.
#[test]
fn a_saved_file_only_python_holds_is_shown_and_kept() {
    let cases: [(&'static [(&str, &str)], &str); 7] = [
        (
            &[PLAIN, ("jobs/pay-bands.json", r#"{"a":"\ud800"}"#)],
            "a lone surrogate that is not shown",
        ),
        (
            &[
                PLAIN,
                (
                    "jobs/pay-bands.json",
                    r#"{"a":{"location":"x","family":"y","levels":[{"level":"L\ud800","median":1}]}}"#,
                ),
            ],
            "a lone surrogate in a level",
        ),
        (
            &[
                PLAIN,
                (
                    "jobs/pay-bands.json",
                    r#"{"a":{"location":"x","family":"y","levels":[{"level":"L1","median":1e400}]},"b":-1e400}"#,
                ),
            ],
            "a number too large",
        ),
        (
            &[
                PLAIN,
                (
                    "jobs/pay-bands.json",
                    r#"{"a\udc00":{"location":"\u00e9","family":"\\ud800","levels":[]}}"#,
                ),
            ],
            "an escaped backslash beside a lone surrogate",
        ),
        (
            &[
                PLAIN,
                (
                    "jobs/pay-bands.json",
                    r#"{"a":{"location":"\ud83d\ude00","family":"y","levels":[{"level":"1","median":1.5e999}]}}"#,
                ),
            ],
            "a surrogate pair beside a number too large",
        ),
        (
            &[
                PLAIN,
                (
                    "jobs/pay-bands.json",
                    r#"{"a":{"location":"\udbc0","family":"y","levels":[]},"b":{"levels":5}}"#,
                ),
            ],
            "a bad row after the line that cannot be printed",
        ),
        (
            &[
                PLAIN,
                (
                    "jobs/pay-bands.json",
                    "{\"a\":{\"location\":\"\u{10f000}\",\"family\":\"y\",\"levels\":[]}}",
                ),
            ],
            "a real character of the stand-in range",
        ),
    ];
    // A fetch would rewrite the file, so only these, with no lone surrogate,
    // are fetched natively.
    let fetched = [
        "a surrogate pair beside a number too large",
        "a real character of the stand-in range",
    ];
    for (files, label) in cases {
        let mut runs = vec![&["jobs", "levels"][..], &["jobs", "levels", "--json"]];
        if fetched.contains(&label) {
            runs.push(&ARGS);
        }
        for args in runs {
            assert_same(&home(files, &reply()), args, true, label);
        }
    }
}
