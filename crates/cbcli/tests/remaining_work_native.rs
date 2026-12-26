//! Work inputs that change while the binary waits for a lock. These cases
//! run the native binary only (#2247).
#![cfg(target_os = "linux")]
mod common;

use common::{observe, strict, Setup, Side};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const SAVED_PM: (&str, &str) = ("day/pm-sent-2026-11-19.md", "Today\n- Ship the sample\n");
const RECEIPT: (&str, &str) = (
    "day/pm-sent-receipt-2026-11-19.json",
    r#"{"id":"slack:D291:123.456"}"#,
);
const BINDING: (&str, &str) = (
    "day/pm-sent-outcome-2026-11-19.json",
    r#"{"digest":"cc035c30bd53b844e0a737f8","revision":"0123456789abcdef0123456789abcdef"}"#,
);

fn spawn_native_tty(home: &common::Home, args: &[&str]) -> (std::process::Child, fs::File) {
    let (reader, tty) = common::terminal_pair();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, home);
    let child = cmd
        .args(args)
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .stderr(tty)
        .spawn()
        .unwrap();
    (child, reader)
}

#[test]
fn promise_accept_keeps_an_unrelated_edit_made_while_waiting() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "promise-accept-unrelated-edit",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            SAVED_PM,
            RECEIPT,
            BINDING,
            (
                "work/projects.yaml",
                "projects:
  sample:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: done
        due: ''
",
            ),
        ],
    });
    let listed = observe(
        &home,
        &["work", "promise", "outcomes", "--json"],
        &Side::Native,
    );
    let rows: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    let proposal = rows["outcomes"][0]["id"].as_str().unwrap();
    common::restore(&home);
    let path = home.data.join("day/.pm-sent-2026-11-19.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let (mut child, _terminal) =
        spawn_native_tty(&home, &["work", "promise", "accept", proposal, "--yes"]);
    assert!(common::waiting_on_lock(&child, &path));
    let projects = home.data.join("work/projects.yaml");
    let before = fs::read_to_string(&projects).unwrap();
    fs::write(
        &projects,
        format!("{before}  other:\n    title: Concurrent edit\n"),
    )
    .unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    let saved = fs::read_to_string(projects).unwrap();
    assert!(saved.contains("Concurrent edit") && saved.contains("closed: done"));
}

#[test]
fn absorb_uses_the_memory_path_current_when_the_lock_is_acquired() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "absorb-memory-path-race",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects: {alpha: {sources: [], memory: old.md}}\n",
            ),
            (
                "decision.md",
                "Owner agreed to ship the synthetic sample.\n",
            ),
            ("old.md", "# Old notes\n"),
            ("new.md", "# New notes\n"),
        ],
    });
    let lock_path = home.data.join("work/.memory-sync.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let source = home.data.join("decision.md");
    let (mut child, _terminal) = spawn_native_tty(
        &home,
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            source.to_str().unwrap(),
        ],
    );
    assert!(common::waiting_on_lock(&child, &lock_path));
    let projects = home.data.join("work/projects.yaml");
    let before = fs::read_to_string(&projects).unwrap();
    fs::write(&projects, before.replace("old.md", "new.md")).unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(home.data.join("old.md")).unwrap(),
        "# Old notes\n"
    );
    let notes = fs::read_to_string(home.data.join("new.md")).unwrap();
    assert_eq!(notes.matches("Owner agreed to ship").count(), 1);
    assert!(fs::read_to_string(projects)
        .unwrap()
        .contains("absorbed: 1 note(s)"));
}

#[test]
fn adding_a_source_keeps_an_edit_made_while_waiting_for_projects() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "source-project-lock-race",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects: {alpha: {sources: []}, other: {title: Before, sources: []}}\n",
            ),
        ],
    });
    let lock_path = home.data.join("work/.projects.yaml.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let (mut child, _terminal) = spawn_native_tty(
        &home,
        &["work", "project", "source", "alpha", "tracker", "DEMO-7"],
    );
    assert!(common::waiting_on_lock(&child, &lock_path));
    let projects = home.data.join("work/projects.yaml");
    let before = fs::read_to_string(&projects).unwrap();
    fs::write(&projects, before.replace("Before", "Concurrent edit")).unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    let text = fs::read_to_string(projects).unwrap();
    assert!(text.contains("Concurrent edit") && text.contains("DEMO-7"));
}
