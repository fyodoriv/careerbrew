//! Issues #6 and #8: `work proofs view monthly --fill` drafts one month's row
//! of a grading document from its collected sources. New in Rust, so no recorded Python answer exists.
//! Synthetic people and companies only.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The exit code and everything the command said. `owner`: the person's own
/// terminal, not an agent's pipe.
fn run(home: &Path, owner: bool, args: &[&str]) -> (Option<i32>, String) {
    run_at(home, "2026-11-20T09:00:00+00:00", owner, args)
}

fn run_at(home: &Path, now: &str, owner: bool, args: &[&str]) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .args(args)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", home.join("bin").display()),
        )
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("SYNTHETIC_JIRA", "synthetic")
        .env("CAREERBREW_NOW", now)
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

/// A `gh` that logs its arguments and runs `body`.
fn gh(home: &Path, body: &str) {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let text = home.join("gh.txt");
    let log = home.join("gh.log");
    std::fs::write(
        &text,
        format!("#!/bin/sh\necho \"$@\" >>'{}'\n{body}\n", log.display()),
    )
    .unwrap();
    // Another process writes the script, or Linux may say "Text file busy".
    let done = Command::new("/usr/bin/install")
        .args(["-m", "755"])
        .args([&text, &bin.join("gh")])
        .status()
        .unwrap();
    assert!(done.success());
}

fn calls(home: &Path) -> Vec<String> {
    std::fs::read_to_string(home.join("gh.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Two pull requests merged in November and one on the last day of October.
const MERGED: &str = r#"cat <<'END'
[{"title":"synthetic importer","url":"https://example.com/pull/1","closedAt":"2026-11-10T09:00:00Z"},
 {"title":"synthetic unjudged","url":"https://example.com/pull/9","closedAt":"2026-11-03T09:00:00Z"},
 {"title":"synthetic late","url":"https://example.com/pull/4","closedAt":"2026-10-31T09:00:00Z"}]
END"#;

fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    gh(temp.path(), "echo '[]'");
    // The pinned clock works only in a marked test home (#1577).
    std::fs::write(temp.path().join(".data.careerbrew-test-owner"), "").unwrap();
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
    let (base, asked, _) = jira(TICKETS);
    let temp = with_jira(true, &base, "");
    let (code, said) = fill(temp.path(), false, "2026-11");
    assert!(
        !asked.lock().unwrap().is_empty(),
        "no ticket planted: {said}"
    );
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("month 2026-11: 2 of 3 claims sourced"),
        "{said}"
    );
    for private in [
        "importer",
        "teammate",
        "example.com",
        "ACME-11",
        "november ticket",
        "127.0.0.1",
    ] {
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

/// The home with a `gh` source and a proof dated a day after its merge.
fn sourced(body: &str) -> tempfile::TempDir {
    let temp = home();
    put(temp.path(), "work/sources.yaml", "sources:\n- kind: gh\n");
    let file = temp.path().join("late.json");
    let late = r#",
 {"claim":"synthetic late fix","date":"2026-11-01","status":"merged","role":"executed",
  "url":"https://example.com/pull/4","fetched_at":"2026-11-01","snapshot":"synthetic",
  "verdict":"pass"}
]"#;
    std::fs::write(&file, PROOFS.replace("\n]", late)).unwrap();
    let (code, said) = run(
        temp.path(),
        false,
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    );
    assert_eq!(code, Some(0), "{said}");
    gh(temp.path(), body);
    temp
}

#[test]
fn work_counts_in_the_month_of_its_merge() {
    let temp = sourced(MERGED);
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("late fix"), "merged in October: {said}");
    assert!(
        said.contains("- pull request: synthetic unjudged, https://example.com/pull/9"),
        "{said}"
    );
    assert!(
        said.contains("## Coverage: 2 of 3 claims sourced"),
        "{said}"
    );
    let (code, said) = fill(temp.path(), true, "2026-10");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("synthetic late fix"), "{said}");
    let first = &calls(temp.path())[0];
    assert!(
        first.contains("--merged-at 2026-09-30..2026-11-21"),
        "{first}"
    );
}

#[test]
fn a_list_is_used_again_for_a_day_and_kept_when_gh_fails() {
    let temp = sourced(MERGED);
    fill(temp.path(), true, "2026-11");
    gh(temp.path(), "exit 1");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(calls(temp.path()).len(), 1, "{said}");
    assert!(said.contains("synthetic unjudged"), "{said}");
    let (code, said) = fill(temp.path(), true, "2026-10");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("warning: a pull request list"), "{said}");
}

#[test]
fn a_month_with_no_source_says_self_reported() {
    let temp = home();
    put(
        temp.path(),
        "work/evidence.jsonl",
        "{\"at\":\"2026-09-12T09:00:00+00:00\",\"kind\":\"note\",\"title\":\"helped a new teammate\"}\n",
    );
    let (code, said) = fill(temp.path(), true, "2026-09");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("## No source for this month"), "{said}");
    assert!(
        said.contains("## Coverage: 0 of 1 claims sourced"),
        "{said}"
    );
    for line in said.lines().filter(|line| line.starts_with("- ")) {
        assert!(line.ends_with("(self-reported)"), "{said}");
    }
}

#[test]
fn tickets_and_threads_of_the_month_are_collected() {
    let temp = home();
    put(
        temp.path(),
        "work/evidence.jsonl",
        concat!(
            "{\"at\":\"2026-11-05T09:00:00.000+0000\",\"kind\":\"jira\",\"title\":\"ACME-5 done\",\"url\":\"https://example.com/browse/ACME-5\"}\n",
            "{\"at\":\"\",\"kind\":\"jira\",\"title\":\"ACME-6 open\",\"url\":\"https://example.com/browse/ACME-6\"}\n",
            "{\"at\":\"2026-11-06T09:00:00+00:00\",\"kind\":\"slack\",\"title\":\"synthetic thread\",\"url\":\"https://example.com/thread/1\"}\n",
        ),
    );
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("- ticket: ACME-5 done"), "{said}");
    assert!(said.contains("- thread: synthetic thread"), "{said}");
    assert!(!said.contains("ACME-6"), "{said}");
    let args = [
        "work", "proofs", "view", "monthly", "--month", "2026-11", "--fill", "--json",
    ];
    let (code, said) = run(temp.path(), true, &args);
    assert_eq!(code, Some(0), "{said}");
    let data: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(
        data["coverage"],
        serde_json::json!({"sourced":2,"claims":2}),
        "{said}"
    );
    assert_eq!(data["not_judged"], 2, "{said}");
}

/// A proof with a supporting link and a merged pull request.
#[test]
fn every_link_of_a_proof_is_looked_at() {
    let doc =
        r#"{"url":"https://example.com/design","snapshot":"synthetic","fetched_at":"2026-11-01"}"#;
    let pull =
        r#"{"url":"https://example.com/pull/9","snapshot":"synthetic","fetched_at":"2026-11-01"}"#;
    for sources in [format!("{doc},{pull}"), format!("{pull},{doc}")] {
        let temp = sourced(MERGED);
        let file = temp.path().join("two.json");
        let two = format!(
            r#"[{{"claim":"synthetic two links","date":"2026-10-01","status":"merged",
"role":"executed","sources":[{sources}],"verdict":"pass"}}]"#
        );
        std::fs::write(&file, two).unwrap();
        let (code, said) = run(
            temp.path(),
            false,
            &["work", "proofs", "save", "--file", file.to_str().unwrap()],
        );
        assert_eq!(code, Some(0), "{said}");
        let (code, said) = fill(temp.path(), true, "2026-11");
        assert_eq!(code, Some(0), "{said}");
        assert!(said.contains("synthetic two links"), "{said}");
        assert!(
            !said.contains("- pull request: synthetic unjudged,"),
            "judged: {said}"
        );
        let (code, said) = fill(temp.path(), true, "2026-10");
        assert_eq!(code, Some(0), "{said}");
        assert!(!said.contains("two links"), "merged in November: {said}");
    }
}

/// Toronto is UTC-4 in July and UTC-5 on the day of the run.
#[test]
fn an_old_time_is_read_in_the_zone_as_it_was_then() {
    let temp = home();
    put(
        temp.path(),
        "settings.yaml",
        "timezone: America/Toronto\nrun_pages: false\n",
    );
    put(
        temp.path(),
        "work/evidence.jsonl",
        concat!(
            "{\"at\":\"2026-07-01T04:30:00+00:00\",\"kind\":\"jira\",\"title\":\"ACME-7 july\",\"url\":\"https://example.com/browse/ACME-7\"}\n",
            "{\"at\":\"2026-07-01T03:30:00+00:00\",\"kind\":\"jira\",\"title\":\"ACME-8 june\",\"url\":\"https://example.com/browse/ACME-8\"}\n",
        ),
    );
    for (month, has, lacks) in [
        ("2026-07", "ACME-7", "ACME-8"),
        ("2026-06", "ACME-8", "ACME-7"),
    ] {
        // A December clock: the offset today is not the offset in July.
        let args = [
            "work", "proofs", "view", "monthly", "--month", month, "--fill",
        ];
        let (code, said) = run_at(temp.path(), "2026-12-20T09:00:00+00:00", true, &args);
        assert_eq!(code, Some(0), "{said}");
        assert!(said.contains(has), "{month}: {said}");
        assert!(!said.contains(lacks), "{month}: {said}");
    }
}

#[test]
fn a_saved_list_is_for_one_source_and_outlives_a_failed_refresh() {
    let temp = sourced(MERGED);
    fill(temp.path(), true, "2026-11");
    gh(temp.path(), "exit 1");
    let args = [
        "work", "proofs", "view", "monthly", "--month", "2026-11", "--fill",
    ];
    let (code, said) = run_at(temp.path(), "2026-11-22T09:00:00+00:00", true, &args);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(calls(temp.path()).len(), 2, "a day old: {said}");
    assert!(said.contains("synthetic unjudged"), "{said}");
    assert!(said.contains("warning: a pull request list"), "{said}");
    put(
        temp.path(),
        "work/sources.yaml",
        "sources:\n- kind: gh\n  author: sam-example\n",
    );
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(calls(temp.path()).len(), 3, "another author: {said}");
    assert!(!said.contains("synthetic unjudged"), "{said}");
}

/// A `gh` with a merge in October and one in November, which keeps to the
/// days it is asked for.
const TWO_MONTHS: &str = r#"for a in "$@"; do case $a in *..*) to=${a#*..} ;; esac; done
old='{"title":"synthetic first step","url":"https://example.com/pull/21","closedAt":"2026-10-10T09:00:00Z"}'
new='{"title":"synthetic second step","url":"https://example.com/pull/22","closedAt":"2026-11-15T09:00:00Z"}'
if [ "$to" \< 2026-11-15 ]; then echo "[$old]"; else echo "[$old,$new]"; fi"#;

#[test]
fn a_claim_stands_in_one_month_whichever_month_is_filled() {
    let temp = sourced(TWO_MONTHS);
    put(
        temp.path(),
        "work/evidence.jsonl",
        "{\"at\":\"2026-10-12T09:00:00+00:00\",\"kind\":\"jira\",\"title\":\"ACME-9 ticket\",\"url\":\"https://example.com/browse/ACME-9\"}\n",
    );
    let sources = ["pull/21", "pull/22", "browse/ACME-9"]
        .map(|end| {
            format!(
                r#"{{"url":"https://example.com/{end}","snapshot":"synthetic","fetched_at":"2026-11-01"}}"#
            )
        })
        .join(",");
    let file = temp.path().join("two.json");
    std::fs::write(
        &file,
        format!(
            r#"[{{"claim":"synthetic two steps","date":"2026-10-01","status":"merged",
"role":"executed","sources":[{sources}],"verdict":"pass"}}]"#
        ),
    )
    .unwrap();
    let (code, said) = run(
        temp.path(),
        false,
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    );
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = fill(temp.path(), true, "2026-10");
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("two steps"), "done in November: {said}");
    assert!(!said.contains("ACME-9"), "its proof has it: {said}");
    assert!(!said.contains("first step"), "its proof has it: {said}");
    assert!(!said.contains("second step"), "not of October: {said}");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("synthetic two steps"), "{said}");

    // A list saved by the shorter question does not answer the new one.
    let saved = temp.path().join("data/work/proofs/months/2026-10.json");
    let mut list: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&saved).unwrap()).unwrap();
    for source in list["asked"].as_array_mut().unwrap() {
        source.as_array_mut().unwrap().truncate(3);
    }
    std::fs::write(&saved, list.to_string()).unwrap();
    let before = calls(temp.path()).len();
    let (code, said) = fill(temp.path(), true, "2026-10");
    assert_eq!(code, Some(0), "{said}");
    assert!(calls(temp.path()).len() > before, "fetched again: {said}");
}

/// Review leftover (#3053): a list read before midnight may miss a merge.
#[test]
fn a_saved_list_is_used_only_on_the_day_it_was_read() {
    let temp = sourced(MERGED);
    let args = [
        "work", "proofs", "view", "monthly", "--month", "2026-11", "--fill",
    ];
    for (now, reads) in [
        ("2026-11-20T23:50:00+00:00", 1),
        ("2026-11-20T23:59:00+00:00", 1),
        ("2026-11-21T00:10:00+00:00", 2),
    ] {
        let (code, said) = run_at(temp.path(), now, true, &args);
        assert_eq!(code, Some(0), "{said}");
        assert_eq!(calls(temp.path()).len(), reads, "{now}: {said}");
    }
}

const UP: u8 = 0;
const DOWN: u8 = 1;
/// It answers the search with no ticket and no error.
const NONE_FOUND: u8 = 2;

/// A jira on this computer. It answers the sign-in check and one search, and
/// keeps each request line.
fn jira(found: &'static str) -> (String, Arc<Mutex<Vec<String>>>, Arc<AtomicU8>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::new(AtomicU8::new(UP));
    let (log, mode) = (asked.clone(), state.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            log.lock().unwrap().push(first.clone());
            let mode = mode.load(Ordering::SeqCst);
            let (status, body) = if mode == DOWN {
                ("500 Broken", "{}")
            } else if first.contains("/search/") && mode == NONE_FOUND {
                ("200 OK", r#"{"isLast":true,"issues":[]}"#)
            } else if first.contains("/search/") {
                ("200 OK", found)
            } else {
                ("200 OK", "{}")
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    (base, asked, state)
}

/// One ticket resolved in November and one in October.
const TICKETS: &str = r#"{"isLast":true,"issues":[
 {"key":"ACME-11","fields":{"summary":"synthetic november ticket","resolutiondate":"2026-11-07T09:00:00.000+0000"}},
 {"key":"ACME-12","fields":{"summary":"synthetic october ticket","resolutiondate":"2026-10-07T09:00:00.000+0000"}}]}"#;

fn with_jira(on: bool, base: &str, more: &str) -> tempfile::TempDir {
    let temp = home();
    if on {
        put(
            temp.path(),
            "settings.yaml",
            "timezone: Etc/UTC\nrun_pages: false\nproofs_fetch_tickets: true\n",
        );
    }
    put(
        temp.path(),
        "work/sources.yaml",
        &format!(
            "sources:\n- kind: jira\n  base_url: {base}\n  token: env:SYNTHETIC_JIRA\n  jql: project = ACME ORDER BY updated\n{more}"
        ),
    );
    temp
}

#[test]
fn closed_tickets_are_not_fetched_until_the_setting_is_on() {
    let (base, asked, _) = jira(TICKETS);
    let temp = with_jira(false, &base, "");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(asked.lock().unwrap().is_empty(), "{said}");
    assert!(!said.contains("ACME-11"), "{said}");
    assert!(!said.contains("warning:"), "{said}");
}

#[test]
fn a_cut_ticket_list_does_not_complete_the_month() {
    let (base, asked, _) = jira(r#"{"isLast":false,"issues":[]}"#);
    let temp = with_jira(true, &base, "");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("warning:")
            && said.contains("cut")
            && said.contains("careerbrew connect jira"),
        "{said}"
    );
    let reads = asked.lock().unwrap().len();
    fill(temp.path(), true, "2026-11");
    assert!(asked.lock().unwrap().len() > reads);
}

#[test]
fn the_closed_tickets_of_the_month_are_fetched_once_a_day_and_kept() {
    let (base, asked, state) = jira(TICKETS);
    let temp = with_jira(true, &base, "");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("- ticket: ACME-11: synthetic november ticket"),
        "{said}"
    );
    assert!(!said.contains("ACME-12"), "resolved in October: {said}");
    assert!(!said.contains("No source for this month"), "{said}");
    assert!(!said.contains("warning:"), "{said}");
    let search = asked.lock().unwrap().last().unwrap().clone();
    // The source's own filter, without its order, and the days of the list.
    for part in [
        "jql=%28project%20%3D%20ACME%29%20AND%20resolved",
        "2026-09-30",
        "2026-11-21",
    ] {
        assert!(search.contains(part), "{part}: {search}");
    }
    assert!(!search.contains("ORDER"), "{search}");
    let saved = temp
        .path()
        .join("data/work/proofs/months/2026-11-tickets.json");
    assert!(saved.is_file(), "{said}");

    let reads = asked.lock().unwrap().len();
    state.store(DOWN, Ordering::SeqCst);
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(asked.lock().unwrap().len(), reads, "the same day: {said}");
    assert!(said.contains("ACME-11"), "{said}");

    let args = [
        "work", "proofs", "view", "monthly", "--month", "2026-11", "--fill",
    ];
    let (code, said) = run_at(temp.path(), "2026-11-21T00:10:00+00:00", true, &args);
    assert_eq!(code, Some(0), "{said}");
    assert!(asked.lock().unwrap().len() > reads, "a new day: {said}");
    assert!(said.contains("ACME-11"), "the saved list stays: {said}");
    assert!(
        said.contains("warning: the closed tickets could not be fetched"),
        "{said}"
    );
    let warning = said
        .lines()
        .find(|line| line.starts_with("warning:"))
        .unwrap();
    assert!(!warning.contains("127.0.0.1"), "no address: {said}");
}

#[test]
fn chat_threads_are_named_as_not_fetched_and_a_later_month_asks_nothing() {
    let (base, asked, _) = jira(r#"{"isLast":true,"issues":[]}"#);
    let temp = with_jira(true, &base, "- kind: slack\n  token: env:SYNTHETIC_JIRA\n");
    let (code, said) = fill(temp.path(), true, "2026-12");
    assert_eq!(code, Some(0), "{said}");
    assert!(asked.lock().unwrap().is_empty(), "a plan only: {said}");
    let (code, said) = fill(temp.path(), false, "2026-09");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("warning: chat threads were not fetched"),
        "{said}"
    );
    assert!(said.contains("no source for this month"), "{said}");
}

#[test]
fn an_empty_answer_replaces_the_saved_tickets() {
    let (base, _, state) = jira(TICKETS);
    let temp = with_jira(true, &base, "");
    let args = [
        "work", "proofs", "view", "monthly", "--month", "2026-11", "--fill",
    ];
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("ACME-11"), "{said}");
    state.store(NONE_FOUND, Ordering::SeqCst);
    let (code, said) = run_at(temp.path(), "2026-11-21T09:00:00+00:00", true, &args);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("ACME-11"), "{said}");
    state.store(DOWN, Ordering::SeqCst);
    let (code, said) = run_at(temp.path(), "2026-11-22T09:00:00+00:00", true, &args);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("warning: the closed tickets"), "{said}");
    assert!(!said.contains("ACME-11"), "an old list is back: {said}");
}

#[test]
fn a_filter_that_names_the_resolved_date_is_part_of_the_saved_question() {
    let (base, asked, _) = jira(TICKETS);
    let temp = with_jira(true, &base, "");
    let filter = |component: &str| {
        put(
            temp.path(),
            "work/sources.yaml",
            &format!(
                "sources:\n- kind: jira\n  base_url: {base}\n  token: env:SYNTHETIC_JIRA\n  jql: resolved >= \"-400d\" AND component = {component}\n"
            ),
        );
    };
    filter("one");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    let reads = asked.lock().unwrap().len();
    filter("two");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        asked.lock().unwrap().len() > reads,
        "another filter: {said}"
    );
}

#[test]
fn config_set_turns_the_ticket_fetch_on() {
    let (base, asked, _) = jira(TICKETS);
    let temp = with_jira(false, &base, "");
    let (code, said) = run(
        temp.path(),
        true,
        &["config", "set", "proofs_fetch_tickets", "true"],
    );
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = fill(temp.path(), true, "2026-11");
    assert_eq!(code, Some(0), "{said}");
    assert!(!asked.lock().unwrap().is_empty(), "{said}");
    assert!(said.contains("ACME-11"), "{said}");
}
