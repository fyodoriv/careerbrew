//! `work feed add` on a terminal next to a project file that is no mapping or
//! cannot be opened (#2496). An open error stops publication after ingestion.
//! For readable files the answers are recorded on Linux.
//!
//! Python prints the `added` line, then may crash on the file. A traceback
//! holds the paths of the recording machine, so an answer keeps the screen
//! before it and its last line.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/sealed_day.rs"]
mod sealed_day;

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

/// Keep stderr separate even when the native process sees a terminal on stdout.
fn import(h: &Home, terminal: bool) -> std::process::Output {
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, h);
    cmd.args(["work", "feed", "add"]).arg(h.data.join(EVENTS.0));
    if !terminal {
        return cmd.output().unwrap();
    }
    let (mut reader, tty) = common::terminal_pair();
    let child = cmd
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(cmd);
    let mut child = common::Reaped(child);
    // Read while the child runs: a full pipe would stop it.
    let mut pipe = child.0.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut errors = Vec::new();
        std::io::Read::read_to_end(&mut pipe, &mut errors).unwrap();
        errors
    });
    let mut stdout = Vec::new();
    let deadline = std::time::Instant::now() + common::TERMINAL_READ_TIMEOUT;
    let status = common::read_terminal_until_end(&mut reader, &mut child, &mut stdout, deadline);
    drop(tty);
    std::process::Output {
        status,
        stdout,
        stderr: errors.join().unwrap(),
    }
}

/// An unreadable sealed project file matters only when publishing project memory.
#[test]
fn sealed_projects_stop_import_only_with_business_access_and_sync_on() {
    use careerbrew_vault::{seal, synthetic::key_for_data, MAGIC};
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};
    strict(NOW);
    for damage in ["missing", "wrong", "cut"] {
        for (terminal, sync) in [(true, true), (true, false), (false, true)] {
            let mut h = home("sealed-projects", if sync { &[] } else { &[SYNC_OFF] });
            let path = h.data.join(PROJECTS);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let key_path = Path::new(&h.key);
            let key = key_for_data(&h.data, key_path, true).unwrap();
            let backup = seal(&key, b"projects: {}\n").unwrap();
            let mut saved = backup.clone();
            match damage {
                "missing" => fs::rename(key_path, h.home.join("saved.key")).unwrap(),
                "wrong" => {
                    fs::rename(key_path, h.home.join("saved.key")).unwrap();
                    key_for_data(&h.data, key_path, true).unwrap();
                }
                _ => saved.truncate(MAGIC.len() + 5),
            }
            fs::write(&path, &saved).unwrap();
            let trap = h.home.join("trap");
            fs::write(&trap, "#!/bin/sh\ntouch \"$HOME/called\"\nexit 9\n").unwrap();
            fs::set_permissions(&trap, fs::Permissions::from_mode(0o700)).unwrap();
            for tool in ["python", "python3", "open", "xdg-open", "curl", "sendmail"] {
                std::os::unix::fs::symlink(&trap, h.home.join(tool)).unwrap();
            }
            common::with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", trap.to_str().unwrap());
            let tools = format!("{}:/usr/bin:/bin", h.home.display());
            common::with_env(&mut h, "PATH", &tools);
            let tree = || {
                let mut files = Vec::new();
                sealed_day::tree(&h.data, &mut files);
                files
            };
            let before = tree();
            let mut got = import(&h, terminal);
            assert_eq!(fs::read(&path).unwrap(), saved);
            if terminal && sync {
                assert_eq!(got.status.code(), Some(1), "{damage}: {got:?}");
                assert!(got.stdout.is_empty(), "{got:?}");
                assert_eq!(String::from_utf8(got.stderr).unwrap(), concat!(
                    "error: work/projects.yaml: cannot open the sealed project record ",
                    "(fix: restore the file and its matching key from a backup). Nothing was changed.\n"
                ));
                assert_eq!(tree(), before);
                assert_eq!(Path::new(&h.key).exists(), damage != "missing");
                fs::write(&path, &backup).unwrap();
                if damage != "cut" {
                    fs::rename(h.home.join("saved.key"), &h.key).unwrap();
                }
                got = import(&h, terminal);
            }
            assert!(got.status.success(), "{damage}: {got:?}");
            assert!(got.stderr.is_empty(), "{got:?}");
            assert!(got.stdout.starts_with(b"added 2 event(s)"), "{got:?}");
            let events = fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
            assert_eq!(events.lines().count(), 2);
            assert!(!h.home.join("called").exists());
        }
    }
}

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

/// Intentional difference (#3216): the sync state keeps the event and day of a
/// removed note, so that Undo can restore the note. Python kept no trace.
fn before_undo_record(h: &Home, got: &mut Value) {
    const STATE: &str = "work/memory-sync.json";
    let text = std::fs::read_to_string(h.data.join(STATE)).unwrap();
    let event = careerbrew_memory::digest("gh:7");
    let kept = format!(
        "\"notes\": {{\n        \"{event}\": [\n          null,\n          \"2026-11-19\"\n        ]\n      }}"
    );
    assert_eq!(text.matches(&kept).count(), 1, "{text}");
    let text = common::portable(text.replacen(&kept, "\"notes\": {}", 1), &h.aliases);
    let row = got["files"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row.as_str().unwrap().starts_with(&format!("{STATE} ")))
        .unwrap();
    *row = json!(common::file_line(STATE, text.as_bytes()));
}

fn same_as_python_for(h: &Home, args: &[&str], label: &str, want: &Value) {
    // Replay has no Python, which the Python terminal helper needs.
    let mut got = result(&common::native_terminal(h, args));
    if label == "projects-list-personal" {
        before_undo_record(h, &mut got);
    }
    for key in ["code", "files", "events"] {
        assert_eq!(got[key], want[key], "{label}: {key}");
    }
    let shown = got["stdout"].as_str().unwrap();
    let python = want["stdout"].as_str().unwrap();
    let rest = shown
        .strip_prefix(python)
        .unwrap_or_else(|| panic!("{label}: {shown}"));
    let lines = usize::from(want["code"] == 1);
    if lines == 1 {
        assert!(
            rest.contains("work/projects.yaml, line 1") && rest.contains("fix: "),
            "{rest}"
        );
    }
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

/// Fail just the sync read between settings preflight and event storage.
/// Named pipes order the reads without sleeps or a race against the importer.
#[test]
fn an_unknown_sync_setting_refuses_publication_without_removing_notes() {
    use std::{fs, io::Write, path::Path};
    fn pipe(path: &Path) {
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: name is a live, nul-terminated path in the synthetic fixture.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    }

    strict(NOW);
    let h = home("unknown-sync", &[TRACKED, ("notes/alpha.md", "# alpha\n")]);
    let input = h.data.join(EVENTS.0);
    fs::write(&input, NOTED.1).unwrap();
    assert!(import(&h, true).status.success());
    let note = h.data.join("notes/alpha.md");
    let before = fs::read(&note).unwrap();
    assert_ne!(before, b"# alpha\n");
    fs::write(input, PERSONAL.1).unwrap();
    let projects = h.data.join(PROJECTS);
    let settings = h.data.join("settings.yaml");
    fs::remove_file(&projects).unwrap();
    pipe(&projects);
    let writer = std::thread::spawn(move || {
        // The YAML validator reads first. The sync decision reads second.
        for validation in [true, false] {
            let mut file = fs::File::create(&projects).unwrap();
            fs::remove_file(&projects).unwrap();
            if validation {
                pipe(&projects);
            } else {
                fs::write(&projects, "- a list\n").unwrap();
                pipe(&settings);
            }
            file.write_all(b"- a list\n").unwrap();
        }
        let mut file = fs::File::create(&settings).unwrap();
        fs::remove_file(settings).unwrap();
        file.write_all(&[0xff]).unwrap();
    });
    let result = import(&h, true);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        result.stdout.starts_with(b"added 0 event(s), updated 1"),
        "{result:?}"
    );
    writer.join().unwrap();
    assert_eq!(fs::read(note).unwrap(), before);
}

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
fn a_folder_stops_publication_after_import_only_with_sync_on() {
    strict(NOW);
    let folder = ("work/projects.yaml/inside", "x\n");
    let h = home("projects-folder", &[folder]);
    let want = python_answer(&h, "projects-folder");
    // Python has already written the events when it discovers the folder.
    assert!(want["stdout"]
        .as_str()
        .unwrap()
        .starts_with("added 2 event(s)"));
    common::restore(&h);
    let stopped = import(&h, true);
    assert_eq!(stopped.status.code(), Some(1), "{stopped:?}");
    assert!(stopped.stdout.starts_with(b"added 2 event(s)"));
    // Intentional difference from Python: give a repair instead of a traceback.
    assert_eq!(stopped.stderr, b"error: work/projects.yaml: cannot read the project file (fix: restore the file from a backup). Events were saved. Project memory was not updated.\n");
    std::fs::rename(h.data.join(PROJECTS), h.data.join("work/saved-folder")).unwrap();
    std::fs::write(h.data.join(PROJECTS), "projects: {}\n").unwrap();
    assert!(import(&h, true).stdout.starts_with(b"added 0 event(s)"));
    let off = home("folder-sync-off", &[folder, SYNC_OFF]);
    let added = import(&off, true);
    assert!(added.status.success(), "{added:?}");
    assert!(added.stdout.starts_with(b"added 2 event(s)"));
    assert!(added.stderr.is_empty());
    assert_eq!(
        std::fs::read_to_string(off.data.join("work/feed/events.jsonl"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[test]
fn a_terminal_import_stops_where_python_stops() {
    strict(NOW);
    let cases: [(&'static str, &[(&str, &str)]); 4] = [
        ("projects-list", &[(PROJECTS, "- a list\n")]),
        ("projects-text", &[(PROJECTS, "just text\n")]),
        ("projects-empty-list", &[(PROJECTS, "[]\n")]),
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

/// The terminal reports saved events before a read refusal. A retry adds no duplicates.
#[test]
fn a_terminal_import_refuses_a_file_it_may_not_read() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let want = concat!(
        "error: work/projects.yaml: no permission to read it ",
        "(fix: run chmod u+r work/projects.yaml in the data folder). Events were saved. Project memory was not updated.\n",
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
        assert!(refused.stdout.starts_with("added 2 event(s)"), "{id}");
        assert!(
            refused.stdout.replace('\r', "").ends_with(want),
            "{id}: {}",
            refused.stdout
        );
        assert_eq!(
            std::fs::read_to_string(&projects).unwrap(),
            "projects: {}\n"
        );
        let added = common::terminal_current(&h, &args);
        assert_eq!(added.code, Some(0), "{id}: {}", added.stdout);
        assert!(
            added.stdout.starts_with("added 0 event(s)"),
            "{id}: {}",
            added.stdout
        );
    }
}
