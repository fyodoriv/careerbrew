//! `work feed add` on a terminal next to a project file that is no mapping or
//! cannot be opened (#2496): native equals Python's answers, recorded on
//! Linux.
//!
//! Python prints the `added` line, then may crash on the file. A traceback
//! holds the paths of the recording machine, so an answer keeps the screen
//! before it and its last line.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Observed, Setup, Side};
use oracle::{answer, portable_args, prepare_setup, result, start};
use serde_json::{json, Value};

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const EVENTS: (&str, &str) = (
    "in/events.jsonl",
    concat!(
        r#"{"id":"slack:D1:1","source":"slack","thread":"slack:D1","at":"2026-11-02T08:00:00Z","#,
        r#""title":"the nightly job times out again","actor":"other","to_me":true,"from":"Sam"}"#,
        "\n",
        r#"{"id":"slack:D1:2","source":"slack","thread":"slack:D1","at":"2026-11-02T09:00:00Z","#,
        r#""title":"Thanks! I'll look into the timeout.","actor":"me"}"#,
        "\n",
    ),
);
const PROJECTS: &str = "work/projects.yaml";

/// The screen before a traceback, and the line that names the exception.
fn cut(observed: &Observed) -> Value {
    let mut value = result(observed);
    if let Some((shown, trace)) = observed
        .stdout
        .split_once("Traceback (most recent call last):")
    {
        value["stdout"] = json!(shown);
        value["error"] = json!(trace.trim_end().lines().last().unwrap_or_default());
    }
    value
}

fn python_answer(h: &Home, label: &str) -> Value {
    let file = h.data.join(EVENTS.0);
    let args = ["work", "feed", "add", file.to_str().unwrap()];
    let inputs = json!([portable_args(h, &args), label]);
    answer(
        label,
        json!([start(h, &args), inputs]),
        || json!({"python": cut(&common::observe_tty(h, &args, &Side::Python))}),
    )["python"]
        .take()
}

const SYNC_OFF: (&str, &str) = ("settings.yaml", "project_memory_sync: false\n");
const SYNC_ZERO: (&str, &str) = ("settings.yaml", "project_memory_sync: 0\n");
const SYNC_NULL: (&str, &str) = ("settings.yaml", "project_memory_sync: null\n");

/// `folder`: a folder stands where the file belongs, so nothing opens it.
fn home(id: &'static str, files: &[(&'static str, &'static str)]) -> Home {
    let mut all = vec![PLAIN, EVENTS];
    all.extend_from_slice(files);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: all.leak(),
    })
}

/// The screen and the exit code are Python's. Where Python stops, one
/// sentence stands in the place of the traceback.
fn same_as_python(h: &Home, label: &str, want: &Value) {
    let file = h.data.join(EVENTS.0);
    let args = ["work", "feed", "add", file.to_str().unwrap()];
    same_as_python_for(h, &args, label, want);
}

fn same_as_python_for(h: &Home, args: &[&str], label: &str, want: &Value) {
    // Replay has no Python, which the Python terminal helper needs.
    let got = result(&common::native_terminal(h, args));
    for key in ["code", "files", "events"] {
        assert_eq!(got[key], want[key], "{label}: {key}");
    }
    let shown = got["stdout"].as_str().unwrap();
    let python = want["stdout"].as_str().unwrap();
    let rest = shown
        .strip_prefix(python)
        .unwrap_or_else(|| panic!("{label}: {shown}"));
    let lines = usize::from(want["code"] == 1);
    assert_eq!(rest.lines().count(), lines, "{label}: {rest}");
}

const NOTED: (&str, &str) = (
    "in/noted.jsonl",
    concat!(
        r#"{"id":"gh:7","source":"github","at":"2026-11-19T08:00:00Z","title":"synthetic review","#,
        r#""actor":"other","url":"https://github.com/example/synthetic/pull/7"}"#,
        "\n",
    ),
);
const PERSONAL: (&str, &str) = (
    "in/personal.jsonl",
    concat!(
        r#"{"id":"gh:7","source":"github","at":"2026-11-19T08:00:00Z","title":"synthetic review","#,
        r#""actor":"other","url":"https://github.com/example/synthetic/pull/7","personal":true}"#,
        "\n",
    ),
);
const TRACKED: (&str, &str) = (
    PROJECTS,
    "projects:\n  alpha:\n    memory: notes/alpha.md\n    sources:\n    - {kind: url, ref: 'https://github.com/example/synthetic/pull/7', checked_at: null, status: ''}\n",
);

/// Python drops the note of an event that became personal, and logs it,
/// before it reads the project file.
#[test]
fn a_stopped_import_still_forgets_a_personal_note() {
    strict(NOW);
    let h = home(
        "projects-list-personal",
        &[TRACKED, ("notes/alpha.md", "# alpha\n"), NOTED, PERSONAL],
    );
    let second = h.data.join(PERSONAL.0);
    let second = ["work", "feed", "add", second.to_str().unwrap()];
    // Signed before the first import: the note state it writes names the
    // random home, so its bytes differ between two recordings.
    let signed = start(&h, &second);
    // The first import writes the note. It runs on the side that records
    // or replays, and the home after it is the start of the second one.
    let file = h.data.join(NOTED.0);
    let args = ["work", "feed", "add", file.to_str().unwrap()];
    let first = if oracle::recording() {
        common::observe_tty(&h, &args, &Side::Python)
    } else {
        common::native_terminal(&h, &args)
    };
    assert_eq!(first.code, Some(0), "{}", first.stdout);
    std::fs::write(h.data.join(PROJECTS), "- a list\n").unwrap();
    // Kept difference (#2599): native writes `projects.yaml` under its lock,
    // so it leaves an empty lock file that Python does not.
    let _ = std::fs::remove_file(h.data.join("work/.projects.yaml.lock"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
    let args = second;
    let label = "projects-list-personal";
    let inputs = json!([portable_args(&h, &args), label]);
    let want = answer(
        label,
        json!([signed, inputs]),
        || json!({"python": cut(&common::observe_tty(&h, &args, &Side::Python))}),
    )["python"]
        .take();
    assert!(
        want["events"].to_string().contains("work.memory.forget"),
        "{want}"
    );
    same_as_python_for(&h, &args, label, &want);
}

#[test]
fn a_terminal_import_stops_where_python_stops() {
    strict(NOW);
    let cases: [(&'static str, &[(&str, &str)]); 5] = [
        ("projects-list", &[(PROJECTS, "- a list\n")]),
        ("projects-text", &[(PROJECTS, "just text\n")]),
        ("projects-empty-list", &[(PROJECTS, "[]\n")]),
        ("projects-folder", &[("work/projects.yaml/inside", "x\n")]),
        (
            "projects-list-sync-off",
            &[(PROJECTS, "- a list\n"), SYNC_OFF],
        ),
    ];
    for (id, files) in cases {
        let h = home(id, files);
        let want = python_answer(&h, id);
        same_as_python(&h, id, &want);
    }
}

/// A project file that the user may not read stops the import before the
/// first write, and the repair in the message works. With the sync off the
/// import saves the events, as Python does.
#[test]
fn a_terminal_import_refuses_a_file_it_may_not_read() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let want = concat!(
        "error: work/projects.yaml, whole file: no permission to read it ",
        "(fix: run chmod u+r work/projects.yaml in the data folder). Nothing was changed.\n",
    );
    for (id, files, sync) in [
        ("projects-closed", &[][..], true),
        ("projects-closed-sync-off", &[SYNC_OFF][..], false),
        ("projects-closed-sync-zero", &[SYNC_ZERO][..], false),
        ("projects-closed-sync-null", &[SYNC_NULL][..], false),
    ] {
        let h = home(id, files);
        let projects = h.data.join(PROJECTS);
        std::fs::create_dir_all(projects.parent().unwrap()).unwrap();
        std::fs::write(&projects, "projects: {}\n").unwrap();
        let mode = |bits| {
            std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        let data = || {
            let mut rows = Vec::new();
            common::walk(&h.data, &h.data, &mut rows);
            rows.retain(|row| !row.starts_with("logs"));
            rows.sort();
            rows
        };
        let file = h.data.join(EVENTS.0);
        let args = ["work", "feed", "add", file.to_str().unwrap()];
        let before = data();
        mode(0o000);
        let refused = common::terminal_current(&h, &args);
        mode(0o600);
        if !sync {
            assert_eq!(refused.code, Some(0), "{id}: {}", refused.stdout);
            assert!(
                refused.stdout.starts_with("added 2 event(s)"),
                "{id}: {}",
                refused.stdout
            );
            assert_ne!(data(), before, "{id}");
            let again = common::terminal_current(&h, &args);
            assert!(
                again.stdout.starts_with("added 0 event(s)"),
                "{id}: {}",
                again.stdout
            );
            continue;
        }
        assert_eq!(refused.code, Some(1), "{id}: {}", refused.stdout);
        assert_eq!(refused.stdout.replace('\r', ""), want, "{id}");
        assert_eq!(data(), before, "{id}");
        let added = common::terminal_current(&h, &args);
        assert_eq!(added.code, Some(0), "{id}: {}", added.stdout);
        assert!(
            added.stdout.starts_with("added 2 event(s)"),
            "{id}: {}",
            added.stdout
        );
    }
}
