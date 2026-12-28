//! Issue #6: `work proofs view monthly --fill` drafts one month's row of a
//! grading document. New in Rust, so no recorded Python answer exists.
//! Synthetic people and companies only.

use std::path::Path;
use std::process::Command;

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The exit code and everything the command said. `owner`: the person's own
/// terminal, not an agent's pipe.
fn run(home: &Path, owner: bool, args: &[&str]) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC");
    if owner {
        command.env("CAREERBREW_NATIVE_STDOUT_TTY", "1");
    }
    let out = command.output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

/// Two done items (October, November), one item in review, one open ticket.
const PROOFS: &str = r#"[
 {"claim":"synthetic importer","date":"2026-11-10","status":"shipped","role":"led",
  "co_owners":["Sam Example"],"url":"https://example.com/pull/1",
  "fetched_at":"2026-11-10","snapshot":"synthetic","verdict":"pass"},
 {"claim":"synthetic cleanup","date":"2026-10-11","status":"merged","role":"executed",
  "url":"https://example.com/pull/2","fetched_at":"2026-10-11","snapshot":"synthetic",
  "verdict":"pass"},
 {"claim":"synthetic exporter","date":"2026-11-18","status":"in-review","role":"executed",
  "url":"https://example.com/pull/3","fetched_at":"2026-11-18","snapshot":"synthetic",
  "verdict":"pass"}
]"#;

fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(
        temp.path(),
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\n",
    );
    let file = temp.path().join("proofs.json");
    std::fs::write(&file, PROOFS).unwrap();
    let (code, said) = run(
        temp.path(),
        false,
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    );
    assert_eq!(code, Some(0), "{said}");
    put(
        temp.path(),
        "work/evidence.jsonl",
        "{\"at\":\"2026-11-12T09:00:00+00:00\",\"kind\":\"note\",\"title\":\"helped a new teammate\"}\n",
    );
    temp
}

fn fill(home: &Path, owner: bool, month: &str) -> (Option<i32>, String) {
    run(
        home,
        owner,
        &[
            "work", "proofs", "view", "monthly", "--month", month, "--fill",
        ],
    )
}

fn section<'a>(said: &'a str, name: &str) -> &'a str {
    let from = said.split(&format!("## {name}\n")).nth(1).unwrap_or("");
    from.split("\n## ").next().unwrap()
}

#[test]
fn the_current_month_has_done_work_a_plan_and_no_score() {
    let temp = home();
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    let done = section(&said, "Accomplishments");
    assert!(
        done.contains("- synthetic importer, https://example.com/pull/1 [done, led]"),
        "{said}"
    );
    assert!(
        done.contains("- helped a new teammate (self-reported)"),
        "{said}"
    );
    assert!(!done.contains("cleanup"), "an October item: {said}");
    assert!(!done.contains("exporter"), "not finished: {said}");
    assert!(
        section(&said, "Plan")
            .contains("synthetic exporter, https://example.com/pull/3 [in progress"),
        "{said}"
    );
    assert!(
        said.contains("## Coverage: 2 of 3 claims sourced"),
        "{said}"
    );
    assert!(said.contains("## Scores: not changed"), "{said}");
}

#[test]
fn a_past_month_gets_no_plan_and_a_later_month_no_row() {
    let temp = home();
    let (code, said) = fill(temp.path(), true, "2026-10");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("synthetic cleanup"), "{said}");
    assert!(!said.contains("exporter"), "no plan in the past: {said}");
    let (code, said) = fill(temp.path(), true, "2026-12");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        section(&said, "Plan").contains("synthetic exporter"),
        "{said}"
    );
    assert!(!said.contains("## Accomplishments"), "a plan only: {said}");
    let (code, said) = fill(temp.path(), true, "2027-01");
    assert_eq!(code, Some(2), "{said}");
    assert!(!said.contains("# Grading row"), "{said}");
}

#[test]
fn an_agent_gets_the_counts_and_no_work_text() {
    let temp = home();
    let (code, said) = fill(temp.path(), false, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("month 2026-11: 2 of 3 claims sourced"),
        "{said}"
    );
    for private in ["importer", "teammate", "example.com"] {
        assert!(!said.contains(private), "{private}: {said}");
    }
}

#[test]
fn fill_needs_the_monthly_view_and_a_month() {
    let temp = home();
    for args in [
        &["work", "proofs", "view", "promo", "--fill"][..],
        &["work", "proofs", "view", "monthly", "--fill"],
    ] {
        let (code, said) = run(temp.path(), true, args);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains("--fill needs"), "{said}");
    }
}
