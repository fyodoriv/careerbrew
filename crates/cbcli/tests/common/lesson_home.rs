//! Synthetic lesson home shared by the daily picker and work teacher suites.
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
pub(super) const DAY: &str = "2026-11-20";
pub(super) const ON: &str = "timezone: UTC\ncards_new_per_day: 0\ndaily_lesson: true\n";
/// A card of the owner's own deck, due before `DAY` at 10:00.
const OWN_DECK: &str = "cards:\n- {id: own-1, question: 'Where does the billing service keep its synthetic retry limit?', answer: Synthetic, tags: [ai-python]}\n";
pub(super) const OWN_DUE: &str = r#"{"own-1":{"card_id":1,"state":2,"step":null,"stability":3.5,"difficulty":5.0,"due":"2026-11-20T09:00:00+00:00","last_review":"2026-11-19T09:00:00+00:00"}}"#;
/// A card of `knowledge/cards` with the `ai-python` tag.
pub(super) const PUBLISHED: &str = "kb-8e311336a457";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

pub(super) struct Home(pub(super) tempfile::TempDir, pub(super) PathBuf);

impl Home {
    pub(super) fn new(settings: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("data");
        fs::create_dir_all(&root).unwrap();
        let home = Self(dir, root);
        home.write(".plaintext", "");
        home.write("settings.yaml", settings);
        home
    }

    pub(super) fn corporate(settings: &str) -> Self {
        let home = Self::new(settings);
        home.write("machine.yaml", "role: corporate\n");
        home
    }

    pub(super) fn write(&self, name: &str, text: &str) {
        let path = self.1.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub(super) fn own_card(&self) {
        self.own_deck("mine");
    }

    /// The same due private card, in a deck with any name.
    pub(super) fn own_deck(&self, deck: &str) {
        self.write(&format!("tutor/decks/{deck}.yaml"), OWN_DECK);
        self.write("tutor/card-state.json", OWN_DUE);
    }

    pub(super) fn mistake(&self, pattern: &str, kind: &str) {
        let row = serde_json::json!({
            "at": format!("{DAY}T08:00:00+00:00"), "source": "drill", "pattern": pattern,
            "kind": kind, "detail": "Synthetic", "tip": "Synthetic", "repeat": false,
        });
        let path = self.1.join("tutor/mistakes.jsonl");
        let old = fs::read_to_string(&path).unwrap_or_default();
        self.write("tutor/mistakes.jsonl", &format!("{old}{row}\n"));
    }

    pub(super) fn run(&self, day: &str, time: &str, args: &[&str]) -> String {
        let out = self.output(day, time, args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    pub(super) fn output(&self, day: &str, time: &str, args: &[&str]) -> std::process::Output {
        self.command(day, time, args).output().unwrap()
    }

    pub(super) fn command(&self, day: &str, time: &str, args: &[&str]) -> Command {
        let path = format!("{}:/usr/bin:/bin", self.0.path().join("bin").display());
        let mut cmd = Command::new(BIN);
        cmd.env_clear();
        if self.0.path().join("bin/orca").exists() {
            cmd.env("ORCA_TERMINAL_HANDLE", "synthetic");
        }
        cmd.args(args)
            .current_dir(repo())
            .env("PATH", path)
            .env("HOME", &self.1)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.1),
            )
            .env("CAREERBREW_KEY_FILE", self.0.path().join("key/backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", format!("{day}T{time}:00+00:00"))
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC");
        cmd
    }

    pub(super) fn kept(&self) -> Option<Value> {
        let text = fs::read_to_string(self.1.join("teach/daily.json")).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    }
}

pub(super) fn assert_no_job_talk(lesson: &Value) {
    let text = lesson.to_string().to_lowercase();
    for word in [
        "interview",
        "recruiter",
        "job search",
        "job hunt",
        "sample co",
    ] {
        assert!(!text.contains(word), "{word}: {lesson}");
    }
}
