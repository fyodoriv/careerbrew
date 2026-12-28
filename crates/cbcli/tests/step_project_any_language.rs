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
fn prd_keeps_a_number_written_in_the_plan_slot() {
    let home = empty_home("outline-keeps-slot");
    ok(&home, &["work", "project", "add", "alpha"]);
    let args = ["work", "project", "prd", "alpha"];
    ok(&home, &args);
    let file = "out/prd-alpha.md";
    let filled = read(&home, file).replace("Plan slot: TODO dev weeks", "Plan slot: 3 dev weeks");
    assert!(filled.contains("Plan slot: 3 dev weeks"), "{filled}");
    std::fs::write(home.data.join(file), &filled).unwrap();
    let said = ok(&home, &args);
    assert!(said.starts_with("kept "), "{said}");
    assert_eq!(read(&home, file), filled);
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

#[test]
fn check_status_counts_characters_of_any_language() {
    let home = empty_home("status-letters");
    let add = ["work", "project", "add", "alpha", "--memory", "notes.md"];
    ok(&home, &add);
    let check = |status: &str| {
        run(
            &home,
            &["work", "project", "check", "alpha", "--status", status],
        )
    };
    for status in ["готово — ревью".to_owned(), "é".repeat(200)] {
        let done = check(&status);
        assert_eq!(done.status.code(), Some(0), "{done:?}");
        let saved = read(&home, "work/projects.yaml");
        assert!(saved.contains(&status), "{saved}");
    }
    let before = read(&home, "work/projects.yaml");
    assert_eq!(check("two\nlines").status.code(), Some(2));
    let done = check(&"é".repeat(201));
    assert_eq!(done.status.code(), Some(2), "{done:?}");
    let error = String::from_utf8_lossy(&done.stdout);
    assert!(error.contains("at most 200 characters"), "{error}");
    assert_eq!(read(&home, "work/projects.yaml"), before);
}

#[test]
fn show_prints_a_control_character_in_a_status_as_text() {
    let home = empty_home("status-controls");
    let add = ["work", "project", "add", "alpha", "--memory", "notes.md"];
    ok(&home, &add);
    // A tab is no line break either: it is saved as it is.
    let status = "a\u{1b}[2Jb\tc\rd";
    ok(
        &home,
        &["work", "project", "check", "alpha", "--status", status],
    );
    let saved = read(&home, "work/projects.yaml");
    assert!(saved.contains(r#"status: "a\e[2Jb\tc\rd""#), "{saved}");
    // Only the owner's terminal prints the status.
    let shown = terminal_current(&home, &["work", "project", "show", "alpha"]);
    assert_eq!(shown.code, Some(0), "{}", shown.stdout);
    assert!(
        shown.stdout.contains(r"a\x1b[2Jb\x09c\x0dd"),
        "{:?}",
        shown.stdout
    );
}

#[test]
fn absorb_matches_a_long_lower_case_name_and_reports_a_tie() {
    let home = empty_home("absorb-tie");
    ok(&home, &["work", "project", "add", "alpha"]);
    ok(&home, &["work", "project", "add", "istanbul"]);
    let absorb = |name: &str, text: &str| {
        let path = home.home.join(name);
        std::fs::write(&path, text).unwrap();
        terminal_current(
            &home,
            &["work", "project", "absorb", path.to_str().unwrap()],
        )
    };
    // The lower-case form of the first letter is longer than the letter.
    let done = absorb("one.md", "notes on İstanbul\n");
    assert_eq!(done.code, Some(0), "{}", done.stdout);
    let done = absorb("two.md", "İstanbul and alpha\n");
    assert_eq!(done.code, Some(2), "{}", done.stdout);
    assert!(
        done.stdout.contains("matches alpha, istanbul equally"),
        "{}",
        done.stdout
    );
}

#[test]
fn check_since_reads_a_link_with_a_tab_and_refuses_a_line_break() {
    let home = empty_home("since-link-controls");
    ok(&home, &["work", "project", "add", "alpha"]);
    let since = |link: &str| {
        let saved = format!(
            "projects:\n  alpha:\n    sources:\n    - {{kind: url, ref: \"{link}\", checked_at: '2026-11-18T12:00:00+00:00'}}\n"
        );
        std::fs::write(home.data.join("work/projects.yaml"), saved).unwrap();
        run(&home, &["work", "project", "check", "alpha", "--since"])
    };
    // The YAML escapes put a real tab and a real line break in the link.
    let done = since(r"https://example.org/a\tb");
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let done = since(r"https://example.org/a\nb");
    assert_eq!(done.status.code(), Some(2), "{done:?}");
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(said.contains("holds a line break"), "{said}");
}

#[test]
fn a_name_that_overlaps_an_archived_project_says_why() {
    let home = empty_home("archived-overlap");
    ok(&home, &["work", "project", "add", "alpha-api"]);
    ok(&home, &["work", "project", "archive", "alpha-api"]);
    let done = run(&home, &["work", "project", "add", "alpha-api"]);
    assert_eq!(done.status.code(), Some(2), "{done:?}");
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(said.starts_with("warning: "), "{said}");
    assert!(said.contains("error: "), "{said}");
}

#[test]
fn absorb_finds_the_project_in_a_file_of_any_size_and_language() {
    let home = empty_home("absorb-letters");
    ok(&home, &["work", "project", "add", "alpha"]);
    let absorb = |name: &str, text: String| {
        let path = home.home.join(name);
        std::fs::write(&path, text).unwrap();
        terminal_current(
            &home,
            &["work", "project", "absorb", path.to_str().unwrap()],
        )
    };
    let big = format!("alpha notes\n{}", "é".repeat(600_000));
    // A CRLF line end counts as one character.
    let crlf = format!("{}alpha\r\n", "x\r\n".repeat(9_000));
    let cases = [
        ("one.md", "café notes about alpha\n".to_owned()),
        ("two.md", big),
        ("crlf.md", crlf),
        // As in Python, a mark beside the name ends the word.
        ("mark.md", "notes on alpha\u{301}\n".to_owned()),
    ];
    for (name, text) in cases {
        let done = absorb(name, text);
        assert_eq!(done.code, Some(0), "{name}: {}", done.stdout);
    }
    let done = absorb("three.md", "éalpha is another word\n".to_owned());
    assert!(
        done.stdout.contains("no project matches"),
        "{}",
        done.stdout
    );
}
