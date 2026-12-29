//! The everyday commands as a person runs them: no `CAREERBREW_NOW`, which
//! only tests set (#3187). Synthetic data only.

use std::path::PathBuf;
use std::process::{Command, Output};

/// A made-up home, set up by the program itself.
struct Home {
    _temp: tempfile::TempDir,
    base: PathBuf,
    data: PathBuf,
}

impl Home {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let data = base.join("data");
        std::fs::create_dir(&data).unwrap();
        let home = Self {
            _temp: temp,
            base,
            data,
        };
        home.ok(&["init"]);
        home.ok(&["machine", "set", "personal"]);
        home
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(args)
            .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.base)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.data),
            )
            .env("CAREERBREW_KEY_FILE", self.base.join("backup.key"))
            .env("DO_NOT_TRACK", "1");
        command
    }

    /// The stdout of a command that must succeed.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {}", said(&out));
        String::from_utf8(out.stdout).unwrap()
    }

    /// A project whose one source is marked as read.
    fn with_read_project(self) -> Self {
        self.ok(&["work", "project", "add", "delta"]);
        self.ok(&["work", "project", "source", "delta", "tracker", "PROJ-9"]);
        self.ok(&["work", "project", "check", "delta", "--status", "read it"]);
        self
    }
}

fn said(out: &Output) -> String {
    format!(
        "exit {:?}\n{}{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn encryption_setting_does_not_block_reads_or_allow_plaintext_writes() {
    let home = Home::new().with_read_project();
    let profile = home.data.join("profile.yaml");
    std::fs::write(&profile, "name: Example\n").unwrap();
    home.ok(&["data", "set", "profile.yaml", "--name", "Sample"]);
    let before = std::fs::read(&profile).unwrap();
    assert!(before.starts_with(careerbrew_vault::MAGIC));
    let run = |args: &[&str], mode: &str| {
        home.command(args)
            .env("CAREERBREW_ENCRYPT", mode)
            .output()
            .unwrap()
    };
    for args in [
        ["data", "show", "settings.yaml"].as_slice(),
        &["data", "show", "profile.yaml", "--keys"],
        &["day", "check"],
        &["day", "history"],
    ] {
        let expected = home.run(args);
        for mode in ["off", "on"] {
            let actual = run(args, mode);
            let text = said(&actual);
            assert!(
                !text.contains("native: unsupported")
                    && !text.contains("this input is not supported"),
                "{args:?} {mode}: {text}"
            );
            assert_eq!(text, said(&expected), "{args:?} {mode}");
        }
    }
    let write = run(
        &["data", "set", "profile.yaml", "--name", "Synthetic"],
        "on",
    );
    assert!(!write.status.success());
    assert_eq!(std::fs::read(profile).unwrap(), before);
}

#[test]
fn an_outline_works_after_the_sources_are_marked_read() {
    let home = Home::new().with_read_project();
    for verb in ["explain", "prd"] {
        let wrote = home.ok(&["work", "project", verb, "delta"]);
        assert!(wrote.starts_with("wrote "), "{verb}: {wrote}");
        let outline = home.data.join(format!("out/{verb}-delta.md"));
        let text = std::fs::read_to_string(outline).unwrap();
        assert!(text.contains("PROJ-9"), "{verb}: {text}");
    }
}

#[test]
fn live_status_as_json_with_no_source_says_how_to_start() {
    let home = Home::new();
    let status: serde_json::Value =
        serde_json::from_str(&home.ok(&["work", "live", "status", "--json"])).unwrap();
    let health = &status["health"];
    assert_eq!(health["reason"], "no-sources");
    assert_eq!(
        health["commands"][0],
        "careerbrew work live start --sources <file.yaml>"
    );
    let as_of = health["as_of"].as_str().unwrap();
    careerbrew_vault::clock::aware_at(as_of).unwrap();
}

#[test]
fn handoff_done_names_a_damaged_older_file_and_goes_on() {
    let home = Home::new();
    let day = home.data.join("day");
    std::fs::create_dir_all(&day).unwrap();
    let older = day.join("handoff-2026-01-01.json");
    std::fs::write(
        &older,
        r#"{"day":"2026-01-01","items":[{"id":"h-old","section":"gotchas","text":"Synthetic"},{"id":"h-keep","section":"gotchas","text":"Synthetic too"}]}"#,
    )
    .unwrap();
    std::fs::write(day.join("handoff-2026-01-02.json"), "{broken").unwrap();
    std::fs::write(day.join("handoff-2026-01-03 2.json"), "{}").unwrap();
    let names = [
        "day/handoff-2026-01-02.json",
        "day/handoff-2026-01-03 2.json",
    ];

    let missing = home.run(&["day", "handoff", "done", "nosuch"]);
    let text = said(&missing);
    assert_eq!(missing.status.code(), Some(2), "{text}");
    assert!(text.contains("no handoff item nosuch today"), "{text}");
    for name in names {
        assert!(text.contains(name), "{text}");
    }

    let found = home.run(&["day", "handoff", "done", "h-old"]);
    let text = said(&found);
    assert!(found.status.success(), "{text}");
    assert!(text.contains("handoff: dropped h-old"), "{text}");
    for name in names {
        assert!(text.contains(name), "{text}");
    }
    // The saved file is encrypted now, so read it through the vault.
    let key = home.base.join("backup.key");
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&home.data, &key, create);
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let saved = store.read_text(&older, None, false).unwrap().unwrap();
    assert!(!saved.contains("h-old"), "{saved}");
    assert!(saved.contains("h-keep"), "{saved}");
}

/// Python's `isoformat()`: microseconds only when they are not zero.
#[test]
fn the_live_status_time_keeps_its_microseconds() {
    use careerbrew_cli::steps::rust14::as_of_text;
    let at = |nanos| chrono::DateTime::from_timestamp(1_798_459_200, nanos).unwrap();
    assert_eq!(as_of_text(at(0)), "2026-12-28T12:00:00+00:00");
    assert_eq!(as_of_text(at(999)), "2026-12-28T12:00:00+00:00");
    assert_eq!(
        as_of_text(at(5_000_999)),
        "2026-12-28T12:00:00.005000+00:00"
    );
}

/// The reading commands of the README. An empty or missing record may end
/// any of them with a plain error, never with "this input is not supported".
#[test]
fn no_everyday_reading_command_needs_a_pinned_clock() {
    let home = Home::new().with_read_project();
    let commands: &[&str] = &[
        "actions --json",
        "config",
        "data show settings.yaml",
        "data status",
        "day check",
        "day handoff show",
        "day history",
        "day next",
        "day plan",
        "day question list",
        "exercises list",
        "goals show",
        "machine show",
        "metrics field",
        "metrics time-saved",
        "peer status",
        "report list",
        "review",
        "signals",
        "teach next",
        "work feed pending",
        "work focus",
        "work growth",
        "work live status",
        "work live status --json",
        "work project explain delta",
        "work project list",
        "work project list --json",
        "work project prd delta",
        "work promise list",
        "work tokens",
    ];
    let refused: Vec<String> = commands
        .iter()
        .filter_map(|line| {
            let out = home.run(&line.split(' ').collect::<Vec<_>>());
            let text = said(&out);
            text.contains("native: unsupported")
                .then(|| format!("{line}: {text}"))
        })
        .collect();
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}
