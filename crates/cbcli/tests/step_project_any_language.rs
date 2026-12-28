//! #3070: the project commands accept names, notes and paths in any
//! language, and never drop what the person wrote. Native program only.
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

fn empty_home(id: &'static str) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[PLAIN, ZONE],
    })
}

/// Runs on the home as it is, so one command sees what the last one saved.
fn run(home: &Home, args: &[&str]) -> std::process::Output {
    native_command(home, args).output().unwrap()
}

fn ok(home: &Home, args: &[&str]) -> String {
    let done = run(home, args);
    assert_eq!(done.status.code(), Some(0), "{args:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap()
}

fn read(home: &Home, name: &str) -> String {
    std::fs::read_to_string(home.data.join(name)).unwrap()
}

#[test]
fn an_outline_keeps_a_filled_document() {
    let home = empty_home("outline-keeps-text");
    ok(&home, &["work", "project", "add", "alpha"]);
    for command in ["explain", "prd"] {
        let args = ["work", "project", command, "alpha"];
        let file = format!("out/{command}-alpha.md");
        ok(&home, &args);
        // An outline nobody touched is written again.
        assert!(ok(&home, &args).starts_with("wrote "), "{command}");
        let filled = read(&home, &file) + "My own synthetic words.\n";
        std::fs::write(home.data.join(&file), &filled).unwrap();
        let said = ok(&home, &args);
        assert!(said.starts_with("kept "), "{command}: {said}");
        assert!(said.contains("--check"), "{command}: {said}");
        assert_eq!(read(&home, &file), filled, "{command}");
    }
}

#[test]
fn add_expands_a_memory_path_as_memory_does() {
    let home = empty_home("add-memory-path");
    std::fs::create_dir_all(home.home.join("notes")).unwrap();
    let cases = [
        ("alpha", "./synthetic-notes.md"),
        ("beta", "~/synthetic-notes.md"),
        ("gamma", "~/notes/"),
    ];
    for (name, path) in cases {
        ok(&home, &["work", "project", "add", name, "--memory", path]);
    }
    let saved = read(&home, "work/projects.yaml");
    assert!(saved.contains("./synthetic-notes.md"), "{saved}");
    assert!(saved.contains("~/synthetic-notes.md"), "{saved}");
    assert!(home.home.join("notes/gamma-research-log.md").is_file());
}

#[test]
fn every_command_takes_the_notes_path_add_accepted() {
    let home = empty_home("notes-path-letters");
    let folder = home.home.join("café");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("заметки.md");
    let path = path.to_str().unwrap();
    ok(
        &home,
        &["work", "project", "add", "alpha", "--memory", path],
    );
    let shown = ok(&home, &["work", "project", "show", "alpha"]);
    assert!(shown.contains("заметки.md"), "{shown}");
    ok(&home, &["work", "project", "check", "alpha"]);
    ok(&home, &["work", "project", "check", "alpha", path]);
    ok(&home, &["work", "project", "check", "alpha", "--since"]);
    ok(&home, &["work", "project", "explain", "alpha"]);
    let removed = ok(&home, &["work", "project", "remove", "alpha", "--yes"]);
    assert!(removed.contains("заметки.md"), "{removed}");
}
