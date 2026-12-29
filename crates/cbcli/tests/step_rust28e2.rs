//! rust-28e2 native handlers: parity with the Python CLI in synthetic homes
//! for "day.sessions-page" (the host document on stdin, `--save-url` and
//! `--show-url`). Every host value is synthetic.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;
use std::io::{ErrorKind, Write};
use std::process::{Child, Command, Stdio};

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-30T09:00:00";

/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PAGES_OFF: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");

const HOST: &str = r#"{"sessions": [
 {"id": "syn-a", "title": "Synthetic alpha", "cwd": "/tmp/work/alpha", "branch": "feat/a", "pr": "https://github.example.com/o/alpha/pull/7", "ci": "pass", "running": true, "last": "writing <tests> & docs"},
 {"id": "syn-b", "title": "beta \"quoted\"", "cwd": "/tmp/work/beta/", "ci": "none", "waits": "CI", "deadline": "10:30"},
 {"id": "syn-c", "title": "Gamma", "running": false},
 {"id": "syn-d", "title": "Delta 🟢", "pr": "https://github.example.com/o/delta/pull/12/", "ci": "pending", "running": true}
],
"merged": [
 {"repo": "zeta", "number": 3, "url": "https://github.example.com/o/zeta/pull/3", "kind": "fix"},
 {"repo": "Alpha", "number": 9, "url": "", "kind": "feat"},
 {"repo": "alpha", "number": 2, "url": "https://github.example.com/o/alpha/pull/2", "kind": "perf"}
],
"decisions": ["keep the synthetic plan", "ship 'it' later"]}"#;

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// Send `input` to the child and close its stdin. A run that refuses can
/// exit before it reads, so a broken pipe is not a failure here.
fn feed(child: &mut Child, input: &[u8]) {
    match child.stdin.take().unwrap().write_all(input) {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => panic!("stdin: {error}"),
        _ => {}
    }
}

/// `observe` with `input` on stdin.
fn observe_in(home: &Home, args: &[&str], side: &Side, input: &str) -> Observed {
    restore(home);
    let mut cmd = match side {
        Side::Python => {
            let mut cmd = python(home, args);
            cmd.env("CAREERBREW_NATIVE", "off");
            cmd
        }
        Side::Console => {
            let mut cmd = python(home, args);
            cmd.env("CAREERBREW_NATIVE_BIN", BIN);
            cmd
        }
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, home);
            cmd
        }
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    feed(&mut child, input.as_bytes());
    let output = child.wait_with_output().unwrap();
    let mut files = Vec::new();
    walk_with(&home.data, &home.data, &mut files, &home.aliases);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: portable(String::from_utf8(output.stdout).unwrap(), &home.aliases),
        files,
        events,
    }
}

const ARGS: &[&str] = &["day", "sessions-page"];

/// The native run serves `input` and matches Python; the console script
/// matches Python too.
fn same_in(home: &Home, input: &str, label: &str) {
    let key = format!("stdin/{}", oracle::next_case());
    let expected = oracle::answer(
        &key,
        serde_json::json!([oracle::start(home, ARGS), input, label]),
        || {
            let want = observe_in(home, ARGS, &Side::Python, input);
            assert_eq!(observe_in(home, ARGS, &Side::Console, input), want);
            oracle::result(&want)
        },
    );
    let direct = observe_in(home, ARGS, &Side::Native, input);
    assert_ne!(direct.code, Some(64), "{label}: refused natively");
    assert_eq!(oracle::result(&direct), expected, "{label}");
}

#[test]
fn the_sessions_page_matches_python() {
    strict(NOW);
    // Route key: "day.sessions-page".
    let empty = home("page-empty", &[SETTINGS, PLAIN]);
    same_in(&empty, "{\"sessions\": []}", "empty page");
    same_in(&empty, HOST, "full page");
    let off = home("page-off", &[PAGES_OFF, PLAIN]);
    same_in(&off, HOST, "pages off");
    // An open ask for a host session lifts it to "now".
    let asked = home(
        "page-asked",
        &[
            SETTINGS,
            PLAIN,
            (
                "day/work-2026-11-30.json",
                "{\"day\": \"2026-11-30\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-syn-1\", \"step\": \"session:syn-c\", \"text\": \"Pick a synthetic name\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-30T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\"}]}",
            ),
        ],
    );
    same_in(&asked, HOST, "open ask");
    // A page from an earlier day gives the merged change.
    let before = home(
        "page-before",
        &[
            SETTINGS,
            PLAIN,
            (
                "out/reports/day-sessions-20261129-090000.json",
                "{\n \"at\": \"2026-11-29T09:00:00+00:00\",\n \"counts\": {\n  \"prs_merged\": 2\n },\n \"run\": \"day-sessions\",\n \"seq\": 4\n}",
            ),
        ],
    );
    same_in(&before, HOST, "merged change");
}

#[test]
fn bad_host_documents_print_pythons_error() {
    strict(NOW);
    let home = home("page-errors", &[SETTINGS, PLAIN]);
    for (doc, label) in [
        ("", "empty input"),
        ("[]", "not an object"),
        ("{\"sessions\": [], \"bad\": 1}", "unknown key"),
        ("{\"merged\": []}", "missing sessions"),
        ("{\"sessions\": {}}", "sessions not a list"),
        ("{\"sessions\": [{\"id\": \"a b\", \"title\": \"t\"}]}", "bad id"),
        (
            "{\"sessions\": [{\"id\": \"a\", \"title\": \"t\"}, {\"id\": \"a\", \"title\": \"u\"}]}",
            "id twice",
        ),
        ("{\"sessions\": [{\"id\": \"a\", \"title\": \"  \"}]}", "empty title"),
        ("{\"sessions\": [{\"id\": \"a\", \"title\": \"t\", \"ci\": \"red\"}]}", "bad ci"),
        ("{\"sessions\": [{\"id\": \"a\", \"title\": \"t\", \"pr\": \"http://x\"}]}", "http pr"),
        ("{\"sessions\": [{\"id\": \"a\", \"title\": \"t\", \"running\": 1}]}", "running not bool"),
        ("{\"sessions\": [{\"id\": \"a\", \"title\": 5}]}", "title not a string"),
        ("{\"sessions\": [{\"id\": \"a\", \"title\": \"a\\nb\"}]}", "two lines"),
        (
            "{\"sessions\": [], \"merged\": [{\"repo\": \"r\", \"number\": 0, \"url\": \"\", \"kind\": \"fix\"}]}",
            "number zero",
        ),
        (
            "{\"sessions\": [], \"merged\": [{\"repo\": \"r\", \"number\": 1.5, \"url\": \"\", \"kind\": \"fix\"}]}",
            "number float",
        ),
        (
            "{\"sessions\": [], \"merged\": [{\"repo\": \"r\", \"number\": 1, \"url\": \"\", \"kind\": \"docs\"}]}",
            "bad kind",
        ),
        ("{\"sessions\": [], \"merged\": [{\"repo\": \"r\"}]}", "merged missing"),
        ("{\"sessions\": [], \"decisions\": [\" \"]}", "empty decision"),
    ] {
        same_in(&home, doc, label);
    }
}

#[test]
fn the_artifact_link_matches_python() {
    strict(NOW);
    let empty = home("url-empty", &[SETTINGS, PLAIN]);
    assert_same(
        &empty,
        &["day", "sessions-page", "--show-url"],
        true,
        "no link",
    );
    assert_same(
        &empty,
        &[
            "day",
            "sessions-page",
            "--save-url",
            "https://claude.example.com/artifact/syn-1",
        ],
        true,
        "save",
    );
    assert_same(
        &empty,
        &[
            "day",
            "sessions-page",
            "--save-url",
            "http://not-https.example",
        ],
        true,
        "save http",
    );
    let saved = prepare_setup(&Setup {
        id: "url-saved",
        cli: &[&[
            "day",
            "sessions-page",
            "--save-url",
            "https://claude.example.com/artifact/syn-2",
        ]],
        files: &[SETTINGS, PLAIN],
    });
    assert_same(
        &saved,
        &["day", "sessions-page", "--show-url"],
        true,
        "show",
    );
}

#[test]
fn the_sessions_page_refuses_what_it_cannot_prove() {
    strict(NOW);
    let redact = home(
        "page-redact",
        &[SETTINGS, PLAIN, ("sensitive-terms.txt", "page\nUS-115\n")],
    );
    same_in(&redact, HOST, "redacted sessions page");
    let home = home("page-odd", &[SETTINGS, PLAIN]);
    for input in [
        "{\"sessions\": [{\"id\": \"a\", \"title\": \"\\ud83d\\udfe2\"}]}",
        "{\r\n\"sessions\": [],\r\n\"messages\": []}\r\n",
        "{\"sessions\": [], \"messages\": [{\"from\": \"a\", \"to\": \"b\", \"sent\": \"09:00\"}, {\"from\": \"b\", \"to\": \"a\", \"sent\": \"09:01\", \"read\": \"09:02\"}]}",
        "{\"sessions\": [], \"messages\": [{\"from\": \"a b\", \"to\": \"b\", \"sent\": \"09:00\"}]}",
        "{\"sessions\": [], \"messages\": [{\"from\": \"a\", \"to\": \"b\"}]}",
        "{\"sessions\": [], \"messages\": 1}",
        "{\"sessions\": [\"\u{1}\"]}",
    ] {
        same_in(&home, input, input);
    }
    for (input, needle) in [
        ("{\"sessions\": [], \"sessions\": []}", "a repeated key"),
        (
            "{\"sessions\": [{\"id\": \"a\", \"title\": \"t\\u001c\"}]}",
            "a control character",
        ),
        (
            "{\"sessions\": [], \"b'ad\": 1}",
            "The sessions page cannot be built",
        ),
    ] {
        stopped_in(&home, input, needle);
    }
}

/// The native run ends the command itself, with no page.
fn stopped_in(home: &Home, input: &str, needle: &str) {
    let direct = observe_in(home, ARGS, &Side::Native, input);
    assert!(matches!(direct.code, Some(1 | 2)), "{needle}: {direct:?}");
    assert!(direct.stdout.contains(needle), "{needle}: {direct:?}");
}

/// The child is gone before the write, so the pipe is surely broken.
#[test]
fn input_for_a_child_that_already_exited_is_not_a_failure() {
    let mut child = Command::new("/usr/bin/true")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // `wait` would close stdin first; `try_wait` keeps it open.
    while child.try_wait().unwrap().is_none() {
        std::thread::yield_now();
    }
    feed(&mut child, b"{}");
}

/// Negative control: two host documents give different pages.
#[test]
fn the_page_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = home("page-control", &[SETTINGS, PLAIN]);
    let a = observe_in(&home, ARGS, &Side::Native, "{\"sessions\": []}");
    let b = observe_in(&home, ARGS, &Side::Native, HOST);
    assert_eq!(a.code, Some(0));
    assert_eq!(b.code, Some(0));
    assert_ne!(a.stdout, b.stdout);
    assert_ne!(a.files, b.files);
}

#[test]
fn the_sessions_page_takes_a_data_root_with_a_trailing_slash() {
    strict(NOW);
    let mut slash = home("page-slash-root", &[SETTINGS, PLAIN]);
    let root = format!("{}/", slash.data.display());
    with_env(
        &mut slash,
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    same_in(&slash, HOST, "slash root");
}

/// `team_settings.layers` raises on a saved team that is not text.
#[test]
fn the_sessions_page_refuses_a_saved_team_that_is_not_text() {
    strict(NOW);
    let home = home(
        "page-team-not-text",
        &[("settings.yaml", "selected_team: 7\n"), PLAIN],
    );
    stopped_in(&home, HOST, "The sessions page cannot be built");
}

#[test]
fn session_url_success_is_plain_and_errors_are_redacted() {
    strict(NOW);
    let url = "https://example.com/spreadsheet";
    let h = prepare_setup(&Setup {
        id: "url-terms",
        cli: &[&[
            "day",
            "sessions-page",
            "--save-url",
            "https://example.com/spreadsheet",
        ]],
        files: &[
            SETTINGS,
            PLAIN,
            (
                "profile.yaml",
                "sensitive: [artifact, spreadsheet, https]\n",
            ),
        ],
    });
    for args in [
        &["day", "sessions-page", "--save-url", url][..],
        &[
            "day",
            "sessions-page",
            "--save-url",
            "http://example.com/spreadsheet",
        ],
        &["day", "sessions-page", "--show-url"],
    ] {
        assert_same(&h, args, true, "session URL with matching terms");
    }
}

#[test]
fn sessions_page_is_served_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "sessions-page-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[SETTINGS, PLAIN],
    });
    same_in(&h, HOST, "sessions page with a plugin");
    assert_same(
        &h,
        &[
            "day",
            "sessions-page",
            "--save-url",
            "https://example.com/PROJECTZEBRA",
        ],
        true,
        "save a session URL with a plugin",
    );
}

#[test]
fn sessions_page_is_served_with_team_settings() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "session-page-team",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nselected_team: sample\n",
            ),
        ],
    });
    same_in(&h, HOST, "session page with team settings");
}

#[test]
fn session_summary_redacts_a_plugin_term_in_the_headline() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "session-page-headline",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[SETTINGS, PLAIN],
    });
    same_in(&h, HOST, "plugin term in the session summary headline");
    let got = observe_in(&h, ARGS, &Side::Native, HOST);
    assert_eq!(got.code, Some(0));
    let latest = std::fs::read_to_string(h.data.join("out/reports/latest.json")).unwrap();
    let summary: serde_json::Value = serde_json::from_str(&latest).unwrap();
    let headline = summary["headline"].as_str().unwrap();
    assert!(headline.contains("[REDACTED]"));
    assert!(!headline.contains("working"));
}

/// The e2e story pins the clock with an offset and no seconds.
#[test]
fn the_sessions_page_takes_a_pin_without_seconds() {
    strict(NOW);
    let mut h = home("page-short-pin", &[SETTINGS, PLAIN]);
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-29T10:00+00:00");
    same_in(&h, HOST, "sessions page with a short pin");
}
