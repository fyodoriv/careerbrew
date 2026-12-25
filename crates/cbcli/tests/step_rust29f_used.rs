//! `careerbrew start` in a home in daily use (#1835): parity with the Python
//! CLI in synthetic homes with tasks, goals and open inbox items.
//!
//! Its own suite, so the answers record on Linux.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

const USED_TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const USED_QUESTION: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic?\", \"status\": \"open\"}]}",
);
const USED_GOALS: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g1, kind: learn, title: Synthetic graphs, topics: [graphs], minutes_per_day: 90}\n",
);

const PROFILE: (&str, &str) = (
    "profile.yaml",
    "name: Synthetic Person\nemployer: Globexum\ncurrent_level: 3\n",
);
/// Two spaces, a profile term and more than 300 characters.
const LONG_TASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: 'Ship  the Globexum parser xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n",
);
const BROKEN_QUESTION: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic  Globexum\\nsecond line?\", \"status\": \"open\"}]}",
);
const MANY_PROPOSALS: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"p1\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 1\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p2\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 2\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p3\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 3\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p4\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 4\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p5\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 5\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p6\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 6\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p7\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 7\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p8\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 8\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p9\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 9\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p10\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 10\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p11\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 11\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p12\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 12\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p13\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 13\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"goal-1\", \"type\": \"proposal\", \"kind\": \"goal\", \"text\": \"Synthetic goal proposal\", \"why\": \"Synthetic\", \"status\": \"open\"}]}",
);
const DONE_TODAY: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Synthetic shipped task\n  status: done\n  done_at: '2026-11-30T08:00:00'\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const DONE_RESULTS: (&str, &str) = (
    "day/2026-11-30.jsonl",
    "{\"id\": \"r1\", \"kind\": \"note\", \"title\": \"Synthetic shipped thing\", \"at\": \"2026-11-30T08:00:00\"}\n",
);
const PAUSED: (&str, &str) = ("day/watch.json", "{\"state\": \"paused\"}");

/// The pinned Python runs from another checkout than the built program.
fn used(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = home(Setup { id, cli, files }, false);
    native_checkout(&mut h);
    h
}

/// A home in daily use: the refresh is the watcher's work turn and the page
/// lists the overdue task and the open inbox items.
#[test]
fn a_start_in_a_used_home_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-used-tasks", &[PLAIN, USED_TASKS][..]),
        (
            "rust29f-used-question",
            &[PLAIN, USED_TASKS, USED_QUESTION][..],
        ),
        ("rust29f-used-goals", &[PLAIN, USED_TASKS, USED_GOALS][..]),
        ("rust29f-used-goals-only", &[PLAIN, USED_GOALS][..]),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
    }
    // The second start of the day: the log and the cursors are there.
    let again = used(
        "rust29f-used-again",
        &[&["init"], ARGS],
        &[PLAIN, USED_TASKS],
    );
    same(&again, ARGS, false, "used again");
}

/// Without the refresh the page lists the same items, with no Python.
#[test]
fn a_start_in_a_used_home_with_no_refresh_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-no-refresh",
        &[&["init"]],
        &[PLAIN, USED_TASKS, USED_QUESTION],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used no refresh");
}

fn report(h: &Home, name: &str) -> String {
    std::fs::read_to_string(h.data.join("out/reports").join(name)).unwrap()
}

/// The page keeps each text as it is stored; only the JSON summary, which an
/// agent reads, is redacted and cut.
#[test]
fn the_page_keeps_the_raw_text_and_the_summary_does_not() {
    strict(NOW);
    let h = used(
        "rust29f-used-raw",
        &[&["init"]],
        &[PLAIN, PROFILE, LONG_TASK, BROKEN_QUESTION],
    );
    same(&h, ARGS, false, "used raw");
    let page = report(&h, "latest.html");
    assert!(page.contains("Ship  the Globexum parser"), "{page}");
    assert!(page.contains(&"x".repeat(400)), "{page}");
    let summary = report(&h, "latest.json");
    assert!(!summary.contains("Globexum"), "{summary}");
    assert!(!summary.contains(&"x".repeat(301)), "{summary}");
}

/// Open proposals, more next actions than the page holds, and a task done today.
#[test]
fn a_full_page_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-full",
        &[&["init"]],
        &[PLAIN, DONE_TODAY, DONE_RESULTS, MANY_PROPOSALS],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used full page");
    let page = report(&h, "latest.html");
    assert!(page.contains("more in the inbox"), "{page}");
    assert!(page.contains("1 task(s) done today"), "{page}");
}

/// A paused watcher stays paused with `--no-watch`. A start that would turn
/// it on goes to Python before any write.
#[test]
fn a_paused_watcher_is_like_python_or_goes_to_it() {
    strict(NOW);
    let h = used(
        "rust29f-used-paused",
        &[&["init"]],
        &[PLAIN, USED_TASKS, PAUSED],
    );
    same(&h, ARGS, false, "used paused");
    assert_refused_unwritten(&h, &["start", "--no-web"], "paused watcher turned on");
}

#[test]
fn zz_probe() {
    strict(NOW);
    let mut seen = Vec::new();
    const SHORT_TERM: (&str, &str) = (
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: 'Ship  the Globexum parser'\n  status: open\n  due: '2026-11-27'\n  source: user\n",
    );
    const LONG_PLAIN: (&str, &str) = (
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: 'Ship  the parser yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy'\n  status: open\n  due: '2026-11-27'\n  source: user\n",
    );
    for (id, files) in [
        ("probe-short-term", &[PLAIN, PROFILE, SHORT_TERM][..]),
        (
            "probe-long-question",
            &[PLAIN, PROFILE, LONG_PLAIN, BROKEN_QUESTION][..],
        ),
        (
            "probe-short-term-question",
            &[PLAIN, PROFILE, SHORT_TERM, BROKEN_QUESTION][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        for args in [ARGS, &["start", "--no-watch", "--no-web", "--no-refresh"]] {
            restore(&h);
            let mut cmd = std::process::Command::new(BIN);
            base(&mut cmd, &h);
            let out = cmd.args(args).output().unwrap();
            seen.push(format!("{id} {} {:?}", args.len(), out.status.code()));
        }
    }
    panic!("PROBE {}", seen.join("; "));
}
