//! Three hand-over rows served natively: a saved question limit that is no
//! plain number (#2088), a project sync into a memory file that is not there
//! yet (#2088), and odd live `pull` values (#2304).
//!
//! The Python answers are recorded on Linux. Synthetic data only.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;

use common::*;
use oracle::{answer, assert_same, result, start};
use serde_json::{json, Value};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn home(id: &'static str, files: Vec<(&'static str, &'static str)>) -> Home {
    let mut home = seed::prepare_setup(&Setup {
        id,
        cli: &[],
        files: files.leak(),
    });
    native_checkout(&mut home);
    home
}

/// Two open tasks with no competency, so the inbox has two questions to cut.
const TWO_QUESTIONS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Synthetic first task, status: open, impact: 3, urgency: 3, estimate_h: 1}\n- {id: t002, title: Synthetic second task, status: open, impact: 3, urgency: 3, estimate_h: 1}\n",
);

fn limited(id: &'static str, settings: &'static str) -> Home {
    home(id, vec![PLAIN, TWO_QUESTIONS, ("settings.yaml", settings)])
}

/// Python's `int()` reads text, a decimal number and a boolean.
#[test]
fn day_inbox_reads_the_question_limit_as_python_does() {
    strict(NOW);
    for (id, settings) in [
        ("limit-text", "questions_per_day: ' +1 '\n"),
        ("limit-grouped", "questions_per_day: '0_1'\n"),
        ("limit-arabic", "questions_per_day: '١'\n"),
        ("limit-decimal", "questions_per_day: 3.0\n"),
        ("limit-fraction", "questions_per_day: 1.9\n"),
        ("limit-negative-fraction", "questions_per_day: -2.5\n"),
        ("limit-negative-text", "questions_per_day: '-3'\n"),
        ("limit-true", "questions_per_day: true\n"),
        ("limit-false", "questions_per_day: no\n"),
        (
            "limit-huge",
            "questions_per_day: '99999999999999999999999'\n",
        ),
    ] {
        let home = limited(id, settings);
        assert_same(&home, &["day", "inbox"], true, id);
    }
}

/// Python stops with a traceback on these, so one sentence names the fix.
#[test]
fn day_inbox_names_a_question_limit_that_is_no_number() {
    strict(NOW);
    for (id, settings) in [
        ("limit-null", "questions_per_day:\n"),
        ("limit-words", "questions_per_day: five\n"),
        ("limit-decimal-text", "questions_per_day: '3.0'\n"),
        ("limit-list", "questions_per_day: [1]\n"),
        ("limit-infinite", "questions_per_day: .inf\n"),
    ] {
        let home = limited(id, settings);
        let got = observe(&home, &["day", "inbox"], &Side::Native);
        assert_eq!(got.code, Some(2), "{id}: {got:?}");
        assert!(
            got.stdout.contains("questions_per_day in settings.yaml"),
            "{id}: {got:?}"
        );
        assert!(
            !got.files
                .iter()
                .any(|row| row.starts_with("day/inbox.json")),
            "{id} wrote: {got:?}"
        );
    }
}

/// The run, the parsed project file and sync state, and the memory file. The
/// two parsed files are compared as values, not as bytes.
fn synced(home: &Home, seen: Observed) -> Value {
    let read = |rel: &str| std::fs::read_to_string(home.data.join(rel)).ok();
    let mut seen = seen;
    seen.files.retain(|line| {
        !line.starts_with("work/projects.yaml ") && !line.starts_with("work/memory-sync.json ")
    });
    let projects =
        read("work/projects.yaml").map(|text| careerbrew_setup::value::yaml_read(&text).unwrap());
    // The sync state is keyed by the memory file's full path.
    let state = read("work/memory-sync.json").map(|text| {
        let data = home.data.canonicalize().unwrap();
        let text = text
            .replace(data.to_str().unwrap(), "<data>")
            .replace(home.data.to_str().unwrap(), "<data>");
        serde_json::from_str::<Value>(&text).unwrap()
    });
    json!({"run": result(&seen), "projects": projects, "state": state, "memory": read("notes/alpha.md")})
}

/// A linked GitHub item goes into a configured memory file that does not
/// exist yet: the owner terminal makes it, and a pipe writes no note.
#[test]
fn project_sync_makes_a_missing_memory_file_as_python_does() {
    strict(NOW);
    let home = home(
        "sync-missing-memory",
        vec![
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLAIN,
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    memory: notes/alpha.md\n    sources:\n    - {kind: url, ref: 'https://github.com/example/synthetic/pull/7', checked_at: null, status: ''}\n",
            ),
            (
                "work/feed/events.jsonl",
                "{\"id\":\"ev-1\",\"source\":\"github\",\"triage\":\"ask\",\"title\":\"Synthetic review\",\"at\":\"2026-11-20T08:00:00+00:00\",\"url\":\"https://github.com/example/synthetic/pull/7\"}\n",
            ),
        ],
    );
    let args = ["work", "project", "sync"];
    for tty in [false, true] {
        let run = |side: &Side| {
            // The unrecorded terminal runs: only the outer answer is saved.
            let seen = match (tty, side) {
                (true, Side::Native) => native_terminal(&home, &args),
                (true, _) => observe_tty(&home, &args, side),
                (false, _) => observe(&home, &args, side),
            };
            synced(&home, seen)
        };
        let want = answer(
            &format!("synced/{}", oracle::next_case()),
            json!([start(&home, &args), tty]),
            || run(&Side::Python),
        );
        assert_eq!(want["run"]["code"], 0, "tty {tty}: {want}");
        assert_eq!(want["memory"].is_string(), tty, "tty {tty}: {want}");
        assert_eq!(run(&Side::Native), want, "tty {tty}");
    }
}

const SOURCE: &str =
    "sources:\n- name: chat\n  kind: chat\n  required: true\n  adapter: file\n  inbox: /dev/null\n";

/// A feed that trusts its source only when `identity` is the one Python
/// computes for the source.
fn live(id: &'static str, pull: &str, identity: &str) -> Home {
    let state = format!(
        r#"{{"running": true, "checked_at": "2026-11-20T08:59:30+00:00", "validated": {{"chat": {{"identity": "{identity}", "acquired_at": "2026-11-20T08:59:00+00:00"}}}}}}"#
    );
    home(
        id,
        vec![
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/live-sources.yaml",
                leak(format!("{SOURCE}  pull: {pull}\n")),
            ),
            ("work/live/state.json", leak(state)),
        ],
    )
}

/// With no saved direct cycle, Python still computes each source identity.
#[test]
fn live_status_binds_odd_pulls_as_python_does() {
    strict(NOW);
    for (id, pull, identity) in [
        (
            "pull-inf",
            "{limit: .inf, low: -.inf}",
            "0b04adc693c8ba52285f44a1470c18380a41b88341caccd6e72c2a7a8c67d26d",
        ),
        (
            "pull-nan",
            "{x: .nan}",
            "eea7ad8f5759c3498f43dd30c485cff623a7dc3ba956901fa0f84f6159049693",
        ),
        (
            "pull-numbers",
            "{10: b, 2: a, 1.5: c, -3: d}",
            "3559578618088bfe9864e70e63856e6a5c1a332c6993bab0ded1c03f1cb11690",
        ),
        (
            "pull-bools",
            "{true: x, false: y}",
            "ca08dac2cacaeeb674e95040303c3e639b25190a7ea7cac377297a6d40ec0766",
        ),
        (
            "pull-null",
            "{null: x}",
            "1a6a7b2f2653cfe87580dc5df87690bc9b45c479002475cbeee620e99e94c204",
        ),
        (
            "pull-decimal",
            "{limit: 1.5}",
            "f5435a852c0e6fe8fbe4756167a0a9f530a11189d30f65df11454d7c2022111e",
        ),
        (
            "pull-nested",
            "{a: [{1: .inf}]}",
            "7e1838271565c19fb155473189dbeb74338b641902d9d387acb649bfee28b3d2",
        ),
    ] {
        let home = live(id, pull, identity);
        let args = ["work", "live", "status"];
        assert_same(&home, &args, true, id);
        let got = observe(&home, &args, &Side::Native);
        assert!(got.stdout.contains("1 of 1 required"), "{id}: {got:?}");
    }
}

/// A saved direct cycle counts only for the source identity that Python
/// computes, odd `pull` values included.
#[test]
fn live_status_counts_a_direct_cycle_bound_to_an_odd_pull() {
    strict(NOW);
    for (id, pull, binding) in [
        (
            "direct-inf",
            "{limit: .inf}",
            "74f57d0e3940b14254cb6f2850767c4a0e22262e19435ad90e4e7e7c8abd7a72",
        ),
        (
            "direct-number-key",
            "{1: one}",
            "8d734bbbcbfe0ad753b38a2813eb410acec279827ccef39c5f5b5a303fb0bd4e",
        ),
    ] {
        let receipt = format!(
            r#"{{"cycles": 2, "identity": "{binding}", "required": ["chat"], "stored": ["chat"], "status": "ok", "checked_at": "2026-11-20T08:59:00+00:00", "acquired": {{"chat": "2026-11-20T08:58:00+00:00"}}, "errors": false, "failed_sources": []}}"#
        );
        let home = home(
            id,
            vec![
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nfeed_tool_sources:\n- mcp__chat__*=chat\n",
                ),
                (
                    "work/live-sources.yaml",
                    leak(format!("{SOURCE}  pull: {pull}\n")),
                ),
                ("work/feed/direct-cycle.json", leak(receipt)),
                (
                    "work/live/state.json",
                    r#"{"running": false, "checked_at": "2026-11-20T08:59:00+00:00", "validated": {}}"#,
                ),
                (
                    "work/standup.json",
                    r#"{"rows": [], "groups": [], "saved_at": "2026-11-20T08:30:00+00:00"}"#,
                ),
            ],
        );
        let args = ["work", "live", "status"];
        assert_same(&home, &args, true, id);
        let got = observe(&home, &args, &Side::Native);
        assert!(got.stdout.contains("1 of 1 required"), "{id}: {got:?}");
    }
}

/// Python cannot write a date into the identity, with no direct cycle too.
#[test]
fn live_status_names_a_date_in_a_pull_with_no_direct_cycle() {
    strict(NOW);
    let home = live("pull-date", "{since: 2026-11-20}", "none");
    let got = observe(&home, &["work", "live", "status"], &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got.stdout.contains("holds a date"), "{got:?}");
}
