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
        Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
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
            .env("CAREERBREW_ENCRYPT", "off")
            .env("DO_NOT_TRACK", "1")
            .output()
            .unwrap()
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
    chrono::DateTime::parse_from_rfc3339(as_of).unwrap();
}
