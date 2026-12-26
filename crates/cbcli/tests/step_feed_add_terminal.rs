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
    // Replay has no Python, which the Python terminal helper needs.
    let got = result(&common::native_terminal(h, &args));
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
