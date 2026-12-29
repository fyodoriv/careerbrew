//! #3297: a second command saves while `work collect` runs. No sleep: the
//! fake `gh` runs the second command, or the test holds the lock.
mod common;

use common::*;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const SOURCES: (&str, &str) = ("work/sources.yaml", "sources:\n- kind: gh\n");
const FEED: (&str, &str) = (
    "work/feed/events.jsonl",
    "{\"id\": \"pagerduty:P1\", \"source\": \"pagerduty\", \"kind\": \"pagerduty\", \"title\": \"Resolved page\", \"at\": \"2026-11-19T10:00:00+00:00\", \"url\": \"\", \"tags\": [], \"origin\": \"user\", \"evidence\": true, \"personal\": false}\n",
);

fn setup(id: &str, files: &[(&str, &str)], gh: &str) -> Home {
    strict("2026-11-20T09:00:00");
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    fake_tools(&mut h, &[("gh", gh)]);
    h
}

fn run(h: &Home, args: &[&str]) -> (Option<i32>, String) {
    let mut command = std::process::Command::new(BIN);
    command.args(args);
    base(&mut command, h);
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn stored(h: &Home) -> String {
    std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap_or_default()
}

/// Starts a command while the test holds the lock of `file`, and returns
/// when the command waits for it.
fn start_behind_lock(
    h: &Home,
    file: &str,
    args: &[&str],
) -> (Vec<careerbrew_vault::lock::Held>, std::process::Child) {
    let path = h.data.join(file);
    let held = careerbrew_vault::lock::hold_rows(&path).unwrap();
    let mut command = std::process::Command::new(BIN);
    command.args(args);
    base(&mut command, h);
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        waiting_on_lock(&child, &careerbrew_vault::lock::lock_path(&path)),
        "no wait for the lock"
    );
    #[cfg(not(target_os = "linux"))]
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(child.try_wait().unwrap().is_none(), "ended under the lock");
    (held, child)
}

#[test]
fn an_event_marked_personal_during_collect_stays_out() {
    let gh =
        format!("'{BIN}' work feed mark pagerduty:P1 personal >/dev/null || exit 1\nprintf '[]'");
    let h = setup("collect-3297-personal", &[ZONE, PLAIN, SOURCES, FEED], &gh);
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!stored(&h).contains("pagerduty:P1"), "{}", stored(&h));
    assert!(out.contains("evidence: 0 new, 0 total"), "{out}");
}

#[test]
fn a_personal_mark_waits_for_a_collect_that_saves_its_first_row() {
    let h = setup("collect-3297-forget", &[ZONE, PLAIN, FEED], "printf '[]'");
    let (held, mut child) = start_behind_lock(
        &h,
        "work/evidence.jsonl",
        &["work", "feed", "mark", "pagerduty:P1", "personal"],
    );
    std::fs::write(
        h.data.join("work/evidence.jsonl"),
        "{\"id\": \"pagerduty:P1\", \"title\": \"Resolved page\"}\n",
    )
    .unwrap();
    drop(held);
    assert!(child.wait().unwrap().success());
    assert!(!stored(&h).contains("pagerduty:P1"), "{}", stored(&h));
}
