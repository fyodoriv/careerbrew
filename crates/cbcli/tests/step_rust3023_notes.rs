//! An unread project note edit (#3023), against Python's recorded answer. A
//! suite of its own: its recording does not depend on older cases.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;
#[path = "common/terminal.rs"]
mod terminal;
use terminal::observe_tty;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const GH_SOURCE: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- kind: gh\n  author: \"@me\"\n  limit: 5\n",
);
const PRS: &str = r#"[{"number": 7, "title": "fix(api): Design review of latency", "url": "https://example.test/synth/repo/pull/7", "createdAt": "2026-11-18T10:00:00Z", "closedAt": null, "state": "merged", "repository": {"nameWithOwner": "synth/repo"}, "isDraft": false}, {"number": 8, "title": "café notes on an incident", "url": "u8", "createdAt": "2026-11-19T10:00:00Z", "state": "open", "repository": {}, "isDraft": true}]"#;
const NOTES_PROJECT: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth:\n    memory: notes/synth.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// Writes a data file into the home and its snapshot (each run restores
/// the snapshot).
fn add_data(h: &Home, rel: &str, text: &str) {
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for root in [h.data.clone(), snap.join("data")] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A fake `gh` that prints `json` for any arguments (and exits `code`).
fn gh(json: &str, code: i32) -> String {
    format!("printf '%s' '{json}'\nexit {code}")
}

/// The native side may not hand any part of these runs to Python.
fn no_python(h: &mut Home) {
    with_env(h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
}

/// An owner edit careerbrew has not read yet goes into the projects file first,
/// then the new notes are added after it (#3023). The answer is Python's
/// recorded one. Intentional differences: the native writer orders the keys of
/// the projects file another way, so that file is compared as data, and it
/// leaves the lock file of the projects file, which Python did not make.
#[test]
fn work_collect_imports_an_unread_note_edit() {
    strict(NOW);
    const OWNER: &str = "# Synth\n\nstatus: on hold\ntrackers: PROJ-7\nchannels: #synth-eng\n- design: https://example.test/synth/design\n";
    const ARGS: [&str; 2] = ["work", "collect"];
    let mut h = home(
        "rust28p-collect-notes-owner",
        &[ZONE, PLAIN, GH_SOURCE, NOTES_PROJECT],
    );
    add_data(&h, "notes/synth.md", OWNER);
    let calls = h.home.join("gh-calls");
    let tool = format!("printf 'call\\n' >> '{}'\n{}", calls.display(), gh(PRS, 0));
    fake_tools(&mut h, &[("gh", &tool)]);
    no_python(&mut h);
    let read = |rel: &str| std::fs::read_to_string(h.data.join(rel)).unwrap();
    let projects = || careerbrew_setup::value::yaml_read(&read("work/projects.yaml")).unwrap();
    // What a run showed and left: the projects file as data, the note file as text.
    let left = |seen: &Observed| {
        let mut value = oracle::result(seen);
        value["files"].as_array_mut().unwrap().retain(|line| {
            let line = line.as_str().unwrap();
            !line.starts_with("work/projects.yaml ")
                && !line.starts_with("work/.projects.yaml.lock ")
        });
        value["projects"] = projects();
        value["notes"] = read("notes/synth.md").into();
        value
    };

    let key = oracle::next_case();
    let python = oracle::answer(&key, oracle::start(&h, &ARGS), || {
        left(&observe_tty(&h, &ARGS, &Side::Python))
    });
    let mut got = common::native_terminal(&h, &ARGS);
    // Intentional difference #101: Python printed no line for each source.
    got.stdout = common::without_source_counts(&got.stdout);
    assert_eq!(left(&got), python, "an unread note edit");

    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "call\n");
    let (data, notes) = (projects(), read("notes/synth.md"));
    assert!(notes.starts_with(OWNER), "{notes}");
    assert!(notes.contains("Design review of latency"), "{notes}");
    let entry = |kind: &str, reference: &str| serde_json::json!({"kind": kind, "ref": reference, "checked_at": null, "status": ""});
    assert_eq!(
        data["projects"],
        serde_json::json!({"synth": {"memory": "notes/synth.md", "sources": [
            {"kind": "repo", "ref": "synth/repo"},
            entry("tracker", "PROJ-7"),
            entry("chat", "#synth-eng"),
            entry("url", "https://example.test/synth/design"),
            {"kind": "memory", "ref": "notes/synth.md",
             "checked_at": "2026-11-20T09:00:00+00:00", "status": "on hold"},
        ]}})
    );

    // The next sync, on what the first one left: nothing is imported or written twice.
    let second = common::terminal_current(&h, &ARGS);
    assert_eq!(second.code, Some(0), "{second:?}");
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "call\ncall\n");
    assert_eq!(projects(), data);
    assert_eq!(read("notes/synth.md"), notes);
}
