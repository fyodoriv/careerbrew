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
/// A profile term that the printed `next:` command holds.
const COMMAND_TERM: (&str, &str) = ("profile.yaml", "employer: answer\n");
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
const SHIPPED_TODAY: (&str, &str) = (
    "day/2026-11-30.jsonl",
    "{\"id\": \"pr:sample/demo#1\", \"kind\": \"pr\", \"title\": \"A sample change\", \"at\": \"2026-11-30T08:00:00\"}\n",
);
const DISMISSED_GOALS: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"a\", \"type\": \"proposal\", \"kind\": \"goal\", \"status\": \"dismissed\", \"data\": {}, \"decided_at\": \"2026-11-18T10:00:00+00:00\"}, {\"id\": \"b\", \"type\": \"proposal\", \"kind\": \"goal\", \"status\": \"dismissed\", \"data\": {}, \"decided_at\": \"2026-11-18T10:00:00+00:00\"}, {\"id\": \"c\", \"type\": \"proposal\", \"kind\": \"goal\", \"status\": \"dismissed\", \"data\": {}, \"decided_at\": \"2026-11-18T10:00:00+00:00\"}]}",
);
const RESET_GOALS: (&str, &str) = (
    "day/signal-resets.json",
    "{\"resets\": {\"goal|careerbrew\": \"2026-11-20T10:00:00+00:00\"}}",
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

/// The reset forgets three dismissed goals, so the start's inbox puts the new
/// goal before the impact question.
#[test]
fn a_start_in_a_used_home_weighs_signal_resets_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-resets",
        &[&["init"]],
        &[
            PLAIN,
            DONE_TODAY,
            SHIPPED_TODAY,
            DISMISSED_GOALS,
            RESET_GOALS,
        ],
    );
    same(&h, ARGS, false, "used resets");
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    let goal = inbox.find("\"goal-").expect(&inbox);
    let impact = inbox.find("\"impact-").expect(&inbox);
    assert!(goal < impact, "{inbox}");
}

/// Only the watcher checks the kept work records. A start with a refresh
/// goes to Python with any of them, so no configured source is skipped.
#[test]
fn a_start_with_a_kept_work_record_goes_to_python() {
    strict(NOW);
    for (id, files) in [
        (
            "rust29f-used-connector",
            &[
                PLAIN,
                USED_TASKS,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {name: synthetic, kind: jira, base_url: 'https://jira.example.com'}\n",
                ),
            ][..],
        ),
        (
            "rust29f-used-evidence",
            &[
                PLAIN,
                USED_TASKS,
                (
                    "work/evidence.jsonl",
                    "{\"id\": \"e1\", \"kind\": \"note\", \"title\": \"Synthetic note\", \"at\": \"2026-11-20T09:00:00+00:00\"}\n",
                ),
            ][..],
        ),
        (
            "rust29f-used-events",
            &[
                PLAIN,
                USED_TASKS,
                ("work/feed/events.jsonl", "{\"id\": \"synthetic:1\"}\n"),
            ][..],
        ),
        (
            "rust29f-used-rules",
            &[PLAIN, USED_TASKS, ("work/feed-rules.yaml", "rules: []\n")][..],
        ),
        (
            "rust29f-used-notices",
            &[PLAIN, USED_TASKS, ("day/notifications.json", "{}")][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        assert_refused_unwritten(&h, ARGS, id);
    }
}

/// With no tasks the first start of a day refuses these files in the inbox
/// rebuild. Today's log is there on a later start, so it has no rebuild.
#[test]
fn a_later_start_with_a_kept_work_record_goes_to_python() {
    strict(NOW);
    const LOG: (&str, &str) = ("day/log-2026-11-30.md", "# Synthetic log\n");
    // Without a record the same home is served.
    let plain = used("rust29f-later-plain", &[&["init"]], &[PLAIN, LOG]);
    restore(&plain);
    let served = observe(&plain, ARGS, &Side::Native);
    assert_eq!(served.code, Some(0), "a later plain start");
    for (id, files) in [
        (
            "rust29f-later-connector",
            &[
                PLAIN,
                LOG,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {name: synthetic, kind: jira, base_url: 'https://jira.example.com'}\n",
                ),
            ][..],
        ),
        (
            "rust29f-later-events",
            &[PLAIN, LOG, ("work/feed/events.jsonl", "{\"id\": \"synthetic:1\"}\n")][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        assert_refused_unwritten(&h, ARGS, id);
        // The watcher reads a kept event itself.
        if id != "rust29f-later-events" {
            assert_refused_unwritten(&h, &["day", "watch", "once"], id);
        }
    }
}

/// Stale sources in two projects: the page lists three and counts all.
/// The order is never checked first, then oldest, then the file's order.
const STALE_PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  parser:\n    sources:\n    - {kind: tracker, ref: PAR-1, checked_at: null, status: ''}\n    - {kind: tracker, ref: PAR-2, checked_at: null, status: ''}\n    - {kind: tracker, ref: PAR-3, checked_at: '2026-11-01T09:00:00+00:00', status: ''}\n    - {kind: tracker, ref: PAR-4, checked_at: null, status: ''}\n    tasks: [t1]\n  alpha:\n    sources:\n    - {kind: tracker, ref: ALP-1, checked_at: null, status: ''}\n    tasks: []\n",
);

/// A project file next to tasks, on the first start of a day.
#[test]
fn a_start_beside_a_project_file_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-projects",
        &[&["init"]],
        &[PLAIN, USED_TASKS, STALE_PROJECTS],
    );
    same(&h, ARGS, false, "used projects");
    let summary = report(&h, "latest.json");
    assert!(summary.contains("stale-parser"), "{summary}");
}

/// A later start of a day beside a project file. `day watch once` with a
/// stale source still goes to Python, before any write.
#[test]
fn a_later_start_beside_a_project_file_is_like_python() {
    strict(NOW);
    const LOG: (&str, &str) = ("day/log-2026-11-30.md", "# Synthetic log\n");
    let id = "rust29f-later-projects";
    let h = used(id, &[&["init"]], &[PLAIN, LOG, STALE_PROJECTS]);
    same(&h, ARGS, false, id);
    assert_refused_unwritten(&h, &["day", "watch", "once"], id);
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
    // A refresh hands this home to Python, so the case has none.
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used raw");
    let page = report(&h, "latest.html");
    assert!(page.contains("Ship  the Globexum parser"), "{page}");
    assert!(page.contains(&"x".repeat(400)), "{page}");
    let summary = report(&h, "latest.json");
    assert!(!summary.contains("Globexum"), "{summary}");
    assert!(!summary.contains(&"x".repeat(301)), "{summary}");
}

/// Each printed line is redacted, the summary line too.
#[test]
fn the_printed_lines_are_redacted_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-printed",
        &[&["init"]],
        &[PLAIN, COMMAND_TERM, USED_QUESTION],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used printed");
    let printed = observe(&h, args, &Side::Native).stdout;
    assert!(printed.contains("day [REDACTED] q1"), "{printed}");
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
