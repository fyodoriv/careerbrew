//! Issue #6, piece A: one screen to prepare a one-to-one, through
//! `work proofs list --prep`. The rating comes first, a missing source is
//! named, and a pipe gets counts only. New in Rust, so no recorded Python
//! answer exists. Synthetic work and links only.

use std::path::Path;
use std::process::Command;

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The exit code and everything the command said.
fn run(home: &Path, args: &[&str]) -> (Option<i32>, String) {
    // A Friday.
    run_at(home, "2026-11-20T09:00:00+00:00", args)
}

fn run_at(home: &Path, now: &str, args: &[&str]) -> (Option<i32>, String) {
    run_with_calendar(home, now, args, "")
}

fn run_with_calendar(home: &Path, now: &str, args: &[&str], url: &str) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("SYNTHETIC_ICS", url)
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        // The ladders of this checkout.
        .env(
            "CAREERBREW_REPO_DIR",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../.."),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

const PAGE: &str = "work/one-to-one/prep-2026-11-20.md";

const PROOFS: &str = r#"[
 {"claim":"synthetic importer","date":"2026-11-17","status":"shipped","role":"led",
  "co_owners":["Sam Example"],"url":"https://example.com/pull/1",
  "fetched_at":"2026-11-17","snapshot":"synthetic","verdict":"pass"},
 {"claim":"synthetic old work","date":"2026-11-02","status":"shipped","role":"led",
  "co_owners":["Sam Example"],"url":"https://example.com/pull/2",
  "fetched_at":"2026-11-02","snapshot":"synthetic","verdict":"pass"}
]"#;

fn event(day: &str, title: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:{day}-{title}\r\nDTSTART:{day}T140000Z\r\n\
         DTEND:{day}T143000Z\r\nSUMMARY:{title}\r\nEND:VEVENT\r\n"
    )
}

fn calendar(home: &Path, events: &str) {
    let file = home.join("synthetic.ics");
    std::fs::write(
        &file,
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{events}END:VCALENDAR\r\n"),
    )
    .unwrap();
    put(
        home,
        "day/calendars.yaml",
        &format!("calendars:\n- kind: ics\n  path: {}\n", file.display()),
    );
}

/// A data folder where no work is saved yet.
fn bare(extra: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    // Without this mark the program drops `CAREERBREW_NOW` (#1577).
    std::fs::write(temp.path().join(".data.careerbrew-test-owner"), "").unwrap();
    let settings = format!("timezone: Etc/UTC\nrun_pages: false\n{extra}");
    put(temp.path(), "settings.yaml", &settings);
    temp
}

fn home_with(extra: &str) -> tempfile::TempDir {
    let temp = bare(extra);
    let file = temp.path().join("proofs.json");
    std::fs::write(&file, PROOFS).unwrap();
    let (code, said) = run(
        temp.path(),
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    );
    assert_eq!(code, Some(0), "{said}");
    temp
}

/// The answer of the step and the page it saved.
fn prep(home: &Path) -> (String, String) {
    prep_at(home, "2026-11-20T09:00:00+00:00")
}

fn prep_at(home: &Path, now: &str) -> (String, String) {
    let (code, said) = run_at(home, now, &["work", "proofs", "list", "--prep"]);
    assert_eq!(code, Some(0), "{said}");
    let page = std::fs::read_to_string(home.join("data").join(PAGE)).unwrap();
    (said, page)
}

#[test]
fn the_step_is_off_by_default() {
    let home = home_with("");
    let (code, said) = run(home.path(), &["work", "proofs", "list", "--prep"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("config set one_to_one_prep true"), "{said}");
    assert!(!home.path().join("data").join(PAGE).exists());
}

#[test]
fn the_rating_is_first_and_only_newer_work_is_listed() {
    let home = home_with("one_to_one_prep: true\n");
    put(
        home.path(),
        "work/rating.json",
        r#"{"date":"2026-10-01","source":"synthetic review","level":"meets",
            "text":"","areas":{"design":"below"}}"#,
    );
    calendar(
        home.path(),
        &[
            event("20261113", "Manager 1:1"),
            event("20261123", "Manager 1:1"),
        ]
        .concat(),
    );
    let (said, page) = prep(home.path());
    let mut lines = page.lines().filter(|line| !line.is_empty());
    assert_eq!(lines.next(), Some("# One-to-one prep, 2026-11-20"));
    let first = lines.next().unwrap();
    assert!(first.starts_with("> Manager rating: meets"), "{page}");
    assert!(
        page.contains("Next one-to-one: 2026-11-23 14:00, Manager 1:1"),
        "{page}"
    );
    assert!(
        page.contains("- synthetic importer, https://example.com/pull/1 [done, led]"),
        "{page}"
    );
    assert!(!page.contains("synthetic old work, https"), "{page}");
    assert!(page.contains("What would move design to meets?"), "{page}");
    for heading in [
        "## Changed since 2026-11-13",
        "## Gaps",
        "## Proposed priorities",
        "## Questions",
        "## Coverage per month",
    ] {
        assert!(page.contains(heading), "{heading}: {page}");
    }
    // One screen.
    assert!(page.lines().count() <= 45, "{page}");

    // A pipe gets counts only.
    assert!(said.contains("1 changes"), "{said}");
    for private in ["synthetic importer", "example.com", "Manager 1:1", "meets"] {
        assert!(!said.contains(private), "{private}: {said}");
    }
}

#[test]
fn a_calendar_with_no_one_to_one_is_said_in_words() {
    let home = home_with("one_to_one_prep: true\n");
    calendar(home.path(), &event("20261123", "Synthetic standup"));
    let (said, page) = prep(home.path());
    assert!(
        page.contains("No one-to-one is on the calendar in the next 28 days"),
        "{page}"
    );
    assert!(page.contains("## Changed since 2026-11-06"), "{page}");
    assert!(said.contains("next one-to-one: not found"), "{said}");
}

#[test]
fn a_failed_refresh_keeps_tomorrows_meeting_unconfirmed() {
    use std::io::{BufRead, BufReader, Write};
    let home = bare("one_to_one_prep: true\n");
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    put(
        home.path(),
        "day/calendars.yaml",
        "calendars:\n- kind: ics\n  url: env:SYNTHETIC_ICS\n",
    );
    std::thread::spawn(move || {
        let ics = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}END:VCALENDAR\r\n",
            event("20261121", "1:1")
        );
        for (status, body) in [
            ("200 OK", ics.as_str()),
            ("503 Unavailable", ""),
            ("503 Unavailable", ""),
        ] {
            let (mut stream, _) = server.accept().unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let refresh = || {
        let (code, said) = run_with_calendar(
            home.path(),
            "2026-11-20T09:00:00+00:00",
            &["work", "proofs", "list", "--prep"],
            &format!("http://{addr}/team.ics"),
        );
        assert_eq!(code, Some(0), "{said}");
        let page = std::fs::read_to_string(home.path().join("data").join(PAGE)).unwrap();
        (said, page)
    };
    let (_, first) = refresh();
    assert!(first.contains("Next one-to-one: 2026-11-21"), "{first}");
    for _ in 0..2 {
        let (said, page) = refresh();
        assert!(said.contains("next one-to-one: unconfirmed"), "{said}");
        assert!(page.contains("Calendar unread"), "{page}");
        assert!(
            page.contains("Unconfirmed one-to-one: 2026-11-21 14:00, 1:1"),
            "{page}"
        );
        assert!(!page.contains("No one-to-one"), "{page}");
    }
}

#[test]
fn each_missing_source_is_named() {
    let home = home_with("one_to_one_prep: true\n");
    let (said, page) = prep(home.path());
    assert!(page.contains("> No manager rating is saved"), "{page}");
    assert!(page.contains("No calendar is connected"), "{page}");
    assert!(page.contains("No open task"), "{page}");
    assert!(
        said.contains("missing sources: rating, calendar, tasks"),
        "{said}"
    );
}

#[test]
fn an_uncovered_month_is_named() {
    let home = home_with("one_to_one_prep: true\n");
    put(
        home.path(),
        "work/proofs/records.jsonl",
        "{\"claim\":\"synthetic note only\",\"status\":\"shipped\",\"role\":\"led\",\
         \"start\":\"2026-11-10\",\"end\":\"2026-11-10\",\"verdict\":\"pass\"}\n",
    );
    let (said, page) = prep(home.path());
    assert!(
        page.contains("- 2026-10: 0 of 0 claims sourced, uncovered"),
        "{page}"
    );
    assert!(
        page.contains("- 2026-11: 0 of 1 claims sourced, uncovered"),
        "{page}"
    );
    assert!(said.contains("2 of 2 months uncovered"), "{said}");
}

/// An event of the given UTC hours, as `HHMM`.
fn meeting(day: &str, from: &str, to: &str, title: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:{day}-{from}-{title}\r\nDTSTART:{day}T{from}00Z\r\n\
         DTEND:{day}T{to}00Z\r\nSUMMARY:{title}\r\nEND:VEVENT\r\n"
    )
}

#[test]
fn a_meeting_that_ended_today_is_the_last_one() {
    let home = home_with("one_to_one_prep: true\n");
    calendar(
        home.path(),
        &[
            meeting("20261120", "1000", "1030", "Manager 1:1"),
            event("20261123", "Manager 1:1"),
        ]
        .concat(),
    );
    let (_, page) = prep_at(home.path(), "2026-11-20T15:00:00+00:00");
    assert!(page.contains("Next one-to-one: 2026-11-23 14:00"), "{page}");
    assert!(page.contains("## Changed since 2026-11-20"), "{page}");
}

#[test]
fn a_meeting_that_runs_now_is_still_the_next_one() {
    let home = home_with("one_to_one_prep: true\n");
    calendar(
        home.path(),
        &[
            meeting("20261120", "1430", "1530", "Manager 1:1"),
            event("20261123", "Manager 1:1"),
        ]
        .concat(),
    );
    let (_, page) = prep_at(home.path(), "2026-11-20T15:00:00+00:00");
    assert!(page.contains("Next one-to-one: 2026-11-20 14:30"), "{page}");
}

#[test]
fn the_clock_of_the_data_folder_zone_decides() {
    let home = home_with("one_to_one_prep: true\n");
    put(
        home.path(),
        "settings.yaml",
        "timezone: America/Toronto\nrun_pages: false\none_to_one_prep: true\n",
    );
    // 11:00 in Toronto, and the clock there says 10:00.
    calendar(
        home.path(),
        &[
            meeting("20261120", "1600", "1630", "Manager 1:1"),
            event("20261123", "Manager 1:1"),
        ]
        .concat(),
    );
    let (_, page) = prep_at(home.path(), "2026-11-20T15:00:00+00:00");
    assert!(page.contains("Next one-to-one: 2026-11-20"), "{page}");
}

#[test]
fn a_second_run_keeps_the_lines_of_the_person() {
    let home = home_with("one_to_one_prep: true\n");
    let (_, page) = prep(home.path());
    let question = "- synthetic question of my own";
    let notes = "## My notes\n- synthetic idea of my own";
    let edited = page.replace(
        "\n## Coverage per month",
        &format!("{question}\n\n## Coverage per month"),
    );
    put(home.path(), PAGE, &format!("{edited}{notes}\n"));
    put(
        home.path(),
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: synthetic later task\n  status: open\n",
    );
    prep(home.path());
    let (_, page) = prep(home.path());
    for line in [question, "## My notes", "- synthetic idea of my own"] {
        assert_eq!(page.matches(line).count(), 1, "{line}: {page}");
    }
    let at = |line: &str| page.find(line).unwrap();
    assert!(at(question) < at("## Coverage per month"), "{page}");
    // The lines of the program are new.
    assert!(page.contains("synthetic later task"), "{page}");
    assert!(!page.contains("No open task"), "{page}");
}

#[test]
fn the_first_run_needs_no_saved_work() {
    let home = bare("one_to_one_prep: true\n");
    let (said, page) = prep(home.path());
    assert!(page.contains("No judged proof changed"), "{page}");
    assert!(page.contains("No open task"), "{page}");
    assert!(said.contains("0 changes"), "{said}");
}

#[test]
fn an_unreadable_task_list_is_not_an_empty_one() {
    let home = home_with("one_to_one_prep: true\n");
    put(
        home.path(),
        "work/tasks.yaml",
        "tasks: [ {title: synthetic-canary\n",
    );
    let (said, page) = prep(home.path());
    assert!(page.contains("The open tasks cannot be read"), "{page}");
    assert!(!page.contains("No open task"), "{page}");
    assert!(!said.contains("synthetic-canary"), "{said}");
}

#[test]
fn an_error_holds_no_private_text() {
    let home = home_with("one_to_one_prep: true\n");
    put(
        home.path(),
        "work/proofs/records.jsonl",
        "synthetic-canary is not json\n",
    );
    let (code, said) = run(home.path(), &["work", "proofs", "list", "--prep"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(!said.contains("synthetic-canary"), "{said}");
}

#[test]
fn an_unset_setting_is_not_listed() {
    let home = bare("");
    let (code, said) = run(home.path(), &["config", "show"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("one_to_one_prep"), "{said}");
}
