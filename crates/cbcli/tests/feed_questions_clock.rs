//! Issue #3072: a wrong setting or a clock change never stops the feed, and
//! no question for the person is lost. Synthetic events and questions only.
mod port_home;

use port_home::Home;
use std::process::Stdio;
use std::time::{Duration, Instant};

const NOW: &str = "2026-11-20T15:00:00+00:00";
const ASK: &str = concat!(
    r#"{"id":"ev-1","at":"2026-11-17T10:00:00+00:00","source":"slack","kind":"message","actor":"other","title":"Synthetic ask","triage":"act"}"#,
    "\n",
);

/// Exit code and everything said. The test fails when the command does not
/// end, so a loop without an end cannot hang the suite.
fn ends(home: &Home, args: &[&str]) -> (Option<i32>, String) {
    let mut child = home
        .command(NOW, &[], args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            panic!("{args:?} did not end");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn shown(home: &Home) -> String {
    let (code, said) = ends(home, &["work", "feed", "show"]);
    assert_eq!(code, Some(0), "{said}");
    said
}

fn feed_home(settings: &str) -> Home {
    let settings = format!("timezone: Etc/UTC\n{settings}");
    Home::new(&[
        ("settings.yaml", &settings),
        ("work/feed/events.jsonl", ASK),
    ])
}

#[test]
fn a_work_hour_that_is_not_hh_mm_uses_the_default_and_names_the_key_once() {
    for (settings, key, used) in [
        ("work_start: 9am\n", "work_start", "09:00"),
        // YAML reads an unquoted 10:00 as the number 600.
        ("work_start: 10:00\n", "work_start", "09:00"),
        ("work_end: late\n", "work_end", "17:30"),
    ] {
        let said = shown(&feed_home(settings));
        assert!(said.contains("open asks=1 (1 waiting"), "{said}");
        let line = format!("{key} is not HH:MM, so {used} is used");
        assert_eq!(said.matches(&line).count(), 1, "{settings}: {said}");
    }
}

#[test]
fn good_work_hours_name_no_key() {
    let said = shown(&feed_home("work_start: '08:00'\n"));
    assert!(!said.contains("is not HH:MM"), "{said}");
}

/// The id of the question that `day question add` saved or found.
fn add(home: &Home, text: &str) -> String {
    let flag = home.base.join("open");
    std::fs::write(&flag, "").unwrap();
    let recheck = format!("test -e {}", flag.display());
    let out = home.ok(
        NOW,
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            text,
            "--recheck",
            &recheck,
        ],
    );
    out.split_whitespace()
        .find(|word| word.starts_with("q-"))
        .unwrap_or_else(|| panic!("no id: {out}"))
        .to_owned()
}

#[test]
fn two_questions_that_share_a_name_or_a_number_are_both_saved() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\nwork_checkouts: []\n")]);
    for (first, second) in [
        (
            "Should GPT-5 review the synthetic plan?",
            "Is GPT-5 the default for synthetic notes?",
        ),
        (
            "Merge example/repo#7 today?",
            "Add a second test to example/repo#7?",
        ),
        ("Keep the colour in #12?", "Ship the menu from #12?"),
    ] {
        let id = add(&home, first);
        assert_ne!(add(&home, second), id, "{first} / {second}");
        // The same words again are the same question, whatever the case and marks.
        assert_eq!(add(&home, &first.to_uppercase().replace('?', " ?")), id);
    }
}

#[test]
fn a_live_list_with_no_required_source_says_so() {
    for sources in [
        "sources: []\n",
        "sources:\n- {name: chat, kind: chat, adapter: file, inbox: /dev/null}\n",
    ] {
        let home = Home::new(&[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/live-sources.yaml", sources),
        ]);
        let (code, said) = ends(&home, &["work", "feed", "cycle"]);
        assert_eq!(code, Some(1), "{sources}: {said}");
        assert!(said.contains("no required sources"), "{sources}: {said}");
    }
}
