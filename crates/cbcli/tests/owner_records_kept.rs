//! #3296: a command must not overwrite or delete an owner record that the
//! owner did not name. Each case uses a synthetic home and the native
//! binary.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Synthetic Fernet keys (bytes 0 to 31, and 32 bytes of 1), never secrets.
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const OTHER_KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";

struct Home(tempfile::TempDir);

impl Home {
    fn plain() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        home.write("data/.plaintext", "");
        home
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.0.path().join(rel)
    }

    fn text(&self, rel: &str) -> String {
        self.path(rel).display().to_string()
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .env_clear()
            .env("HOME", self.0.path())
            .env("PATH", "/usr/bin:/bin")
            .env("CAREERBREW_HOME", self.path("data"))
            .env("CAREERBREW_KEY_FILE", self.path("keys/data.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(Stdio::null())
            .args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
}

fn out(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn pairing_never_replaces_the_data_key() {
    let home = Home::plain();
    home.write("keys/data.key", KEY);
    for args in [&["pair", "join", OTHER_KEY][..], &["pair", "init"]] {
        let seen = home
            .command(args)
            .env("CAREERBREW_PAIR_KEY_FILE", home.path("keys/data.key"))
            .output()
            .unwrap();
        assert_eq!(seen.status.code(), Some(2), "{args:?}: {}", out(&seen));
        assert!(
            out(&seen).contains("Pairing and data keys need separate files. Nothing changed."),
            "{}",
            out(&seen)
        );
        assert_eq!(home.read("keys/data.key"), KEY, "{args:?}");
    }
}

const DECK: [(&str, &str); 3] = [
    (
        "data/learn/p/concepts.yaml",
        "concepts:\n- id: queue\n  section: basics\n",
    ),
    (
        "data/learn/p/srs/decks/concepts.yaml",
        "cards:\n- id: queue\n  question: q\n  answer: a\n",
    ),
    (
        "data/learn/p/model.json",
        "{\"retests\": {\"queue\": {\"due\": \"2027-01-01\"}}}\n",
    ),
];

#[test]
fn an_import_without_a_concepts_list_keeps_the_deck() {
    let home = Home::plain();
    for (name, text) in DECK {
        home.write(name, text);
    }
    for draft in ["concept: [my-note]\n", "", "{}\n"] {
        home.write("draft.yaml", draft);
        let seen = home.run(&[
            "learn",
            "concepts",
            "p",
            &home.text("draft.yaml"),
            "--consume",
        ]);
        assert_eq!(seen.status.code(), Some(2), "{draft:?}: {}", out(&seen));
        assert!(
            out(&seen).contains("Missing concepts list. Kept the input, deck and retests."),
            "{}",
            out(&seen)
        );
        assert_eq!(home.read("draft.yaml"), draft);
        for (name, text) in DECK {
            assert_eq!(home.read(name), text, "{draft:?}");
        }
    }
}

#[test]
fn a_tour_imported_from_its_saved_place_stays() {
    let home = Home::plain();
    home.write("src/main.txt", "first\nsecond\n");
    let started = home.run(&["learn", "start", "p", "--repo", &home.text("src")]);
    assert_eq!(started.status.code(), Some(0), "{}", out(&started));
    let saved = "data/learn/p/tours/intro.json";
    home.write(
        saved,
        r#"{"repo": "src", "title": "A tour", "steps": [{"file": "main.txt", "line": 2, "description": "Synthetic step."}]}"#,
    );
    let seen = home.run(&[
        "learn",
        "tour",
        "add",
        "p",
        "intro",
        &home.text(saved),
        "--consume",
    ]);
    assert_eq!(seen.status.code(), Some(0), "{}", out(&seen));
    assert!(
        out(&seen).contains("The input is the saved tour. Kept it."),
        "{}",
        out(&seen)
    );
    assert!(home.read(saved).contains("Synthetic step."));
}

fn ladder(id: &str, level: &str) -> String {
    format!(
        "id: {id}\nname: Synthetic\nadded: 2026-11-01\nlevels: [{level}]\ncompetencies:\n  - id: care\n    name: Care\n    weight: 1\n    signals: {{tags: []}}\n    expect: {{{level}: 1}}\n"
    )
}

#[test]
fn a_ladder_id_that_differs_only_in_case_never_overwrites() {
    let home = Home::plain();
    home.write("data/ladders/Ops.yaml", &ladder("Ops", "one"));
    home.write("second.yaml", &ladder("ops", "two"));
    // Ask the disk whether it keeps upper and lower case apart.
    let one_file = home.path("data/ladders/ops.yaml").exists();
    let seen = home.run(&["ladder", "import", &home.text("second.yaml")]);
    let mut names: Vec<_> = fs::read_dir(home.path("data/ladders"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    if one_file {
        assert_eq!(seen.status.code(), Some(2), "{}", out(&seen));
        assert!(
            out(&seen).contains("Ladder IDs differ only in case. Kept Ops."),
            "{}",
            out(&seen)
        );
        assert_eq!(names, ["Ops.yaml"]);
    } else {
        assert_eq!(seen.status.code(), Some(0), "{}", out(&seen));
        assert_eq!(names, ["Ops.yaml", "ops.yaml"]);
    }
    assert_eq!(home.read("data/ladders/Ops.yaml"), ladder("Ops", "one"));
    // The same id still replaces its own file.
    home.write("same.yaml", &ladder("Ops", "two"));
    let again = home.run(&["ladder", "import", &home.text("same.yaml")]);
    assert_eq!(again.status.code(), Some(0), "{}", out(&again));
}

#[test]
fn a_log_after_a_line_without_a_break_stays_readable() {
    let home = Home::plain();
    let first = r#"{"company": "Synthetic Co", "tier": "practice", "stage": "applied", "at": "2026-11-20T09:00:00+00:00", "origin": "user"}"#;
    let log = "data/jobs/applications.jsonl";
    home.write(log, first);
    let seen = home.run(&["jobs", "log", "42", "practice", "screen"]);
    assert_eq!(seen.status.code(), Some(0), "{}", out(&seen));
    let text = home.read(log);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(lines[0], first);
    let [old, new] = [0, 1].map(|at| serde_json::from_str::<serde_json::Value>(lines[at]).unwrap());
    assert_eq!(old["company"], "Synthetic Co");
    assert_eq!(new["company"], "42", "{text}");
    assert_eq!(new["stage"], "screen", "{text}");
    assert!(text.ends_with('\n'), "{text}");
}

#[test]
fn a_stopped_decryption_copy_is_reported() {
    let home = Home(tempfile::tempdir().unwrap());
    home.write("data/notes/note.md", "synthetic record\n");
    let first = home.run(&["data", "encrypt"]);
    assert_eq!(first.status.code(), Some(0), "{}", out(&first));
    // What a decryption leaves when it stops before its rename.
    let copy = "data/notes/.note.md.123.0123abcd.vault.tmp";
    home.write(copy, "synthetic record\n");
    let line = "Interrupted conversion left a plaintext copy. Encryption is incomplete.";
    for (args, code) in [(["data", "encrypt"], 1), (["data", "status"], 0)] {
        let seen = home.run(&args);
        assert_eq!(seen.status.code(), Some(code), "{args:?}: {}", out(&seen));
        let text = out(&seen);
        assert!(text.contains(line), "{text}");
        assert!(
            text.contains("notes/.note.md.123.0123abcd.vault.tmp"),
            "{text}"
        );
        assert!(!text.contains("encryption at rest is on"), "{text}");
    }
    assert!(Path::new(&home.path(copy)).exists(), "the copy stays");
    fs::remove_file(home.path(copy)).unwrap();
    let after = home.run(&["data", "status"]);
    assert!(!out(&after).contains(line), "{}", out(&after));
}
