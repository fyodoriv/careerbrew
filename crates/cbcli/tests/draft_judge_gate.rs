//! Issue #223: the draft judge takes seven scores, a PASS is kept for the
//! exact text, and an agent saves no other text. All text here is synthetic.
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const GOOD: &str = "<@U1> can you approve the synthcanary rename by Friday?\n";
const SOFT: &str = "Just wondering if maybe someone could look at synthcanary\n";
const PASS: &str = "tag=5,ask=5,facts=4,voice=4,links=5,value=5,duplicate=5";
const DIRECTORY: &str = r#"{"channels": [{"id": "C1", "members": ["U1"]}]}"#;
const TARGET: &str = "C1/1700000000.000100";

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(home.data()).unwrap();
        std::fs::set_permissions(home.data(), std::fs::Permissions::from_mode(0o700)).unwrap();
        home.file("dir.json", DIRECTORY);
        home
    }

    fn base(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    fn data(&self) -> PathBuf {
        self.base().join("data")
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.base().join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.base().join(name).to_str().unwrap().to_owned()
    }

    /// The exit code and stdout of one command, as an agent host or a person.
    fn run(&self, agent: bool, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(BIN);
        command
            .args(args)
            .env_clear()
            .env("HOME", self.base().join("home"))
            .env("CAREERBREW_HOME", self.data())
            .env("CAREERBREW_KEY_FILE", self.base().join("key/backup.key"))
            .env("CAREERBREW_ENCRYPT", "on")
            .env("CAREERBREW_EVENTS", "on")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80");
        if agent {
            command.env("CLAUDECODE", "1");
        }
        let out = command.output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

    fn judge(&self, draft: &str, extra: &[&str]) -> (i32, String) {
        let directory = self.path("dir.json");
        let mut args = vec![
            "draft",
            "judge",
            "--draft",
            draft,
            "--channel",
            "C1",
            "--directory",
            &directory,
        ];
        args.extend_from_slice(extra);
        self.run(true, &args)
    }

    fn replace(&self, agent: bool, file: &str) -> (i32, String) {
        self.run(agent, &["draft", "replace", TARGET, "--file", file])
    }
}

fn everything_under(dir: &Path, out: &mut Vec<u8>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            everything_under(&path, out);
        } else {
            out.extend(std::fs::read(path).unwrap());
        }
    }
}

/// The bytes of the saved drafts, without the PASS records.
fn saved_drafts(home: &Home) -> Vec<(PathBuf, Vec<u8>)> {
    let mut saved: Vec<_> = std::fs::read_dir(home.data().join("drafts"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == "txt"))
        .map(|path| (path.clone(), std::fs::read(path).unwrap()))
        .collect();
    saved.sort();
    saved
}

fn refused(got: (i32, String)) {
    assert_eq!(got.0, 1, "{}", got.1);
    assert!(got.1.contains("has no PASS record"), "{}", got.1);
    assert_eq!(got.1.lines().count(), 1, "{}", got.1);
}

#[test]
fn an_agent_saves_only_the_exact_judged_text() {
    let home = Home::new();
    let good = home.file("good.txt", GOOD);
    refused(home.replace(true, &good));

    let (code, out) = home.judge(&good, &["--scores", PASS]);
    assert_eq!(
        (code, out.as_str()),
        (0, "draft judge: PASS for C1 (saved for this exact text)\n")
    );
    let (code, out) = home.replace(true, &good);
    assert_eq!(code, 0, "{out}");
    let (code, out) = home.run(
        true,
        &["draft", "check", "--sent", &good, "--read-back", &good],
    );
    assert_eq!(code, 0, "{out}");

    let saved = saved_drafts(&home);
    assert!(!saved.is_empty());

    let edited = home.file("edited.txt", "<@U1> can you approve it by Monday?\n");
    refused(home.replace(true, &edited));
    refused(home.run(
        true,
        &["draft", "check", "--sent", &edited, "--read-back", &edited],
    ));
    // The flag is for a person at a terminal; a pipe is not one.
    refused(home.run(
        true,
        &["draft", "replace", TARGET, "--file", &edited, "--yes"],
    ));
    // The approved draft is still the saved one.
    assert_eq!(saved_drafts(&home), saved);

    let mut stored = Vec::new();
    everything_under(&home.data(), &mut stored);
    assert!(!String::from_utf8_lossy(&stored).contains("synthcanary"));
}

#[test]
fn a_person_saves_a_draft_edited_by_hand() {
    let home = Home::new();
    let soft = home.file("soft.txt", SOFT);
    let (code, out) = home.replace(false, &soft);
    assert_eq!(code, 0, "{out}");
    let (code, out) = home.run(
        false,
        &["draft", "check", "--sent", &soft, "--read-back", &soft],
    );
    assert_eq!(code, 0, "{out}");
}

#[test]
fn a_low_score_fails_and_needs_a_rewrite() {
    let home = Home::new();
    let soft = home.file("soft.txt", SOFT);
    let rewrite = home.file("new.txt", GOOD);
    let low = "tag=1,ask=5,facts=5,voice=2,links=5,value=5,duplicate=5";

    let (code, out) = home.judge(&soft, &["--scores", low]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("needs --rewrite FILE"), "{out}");
    let (code, out) = home.judge(&soft, &["--scores", low, "--rewrite", &soft]);
    assert_eq!(code, 2, "the same text is no rewrite: {out}");

    let (code, out) = home.judge(&soft, &["--scores", low, "--rewrite", &rewrite]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FAIL tag=1, voice=2"), "{out}");
    assert!(out.contains("use a fresh judge"), "{out}");
    assert!(!out.contains("synthcanary"), "{out}");
    refused(home.replace(true, &soft));
}

#[test]
fn the_latest_verdict_wins() {
    let home = Home::new();
    let good = home.file("good.txt", GOOD);
    let rewrite = home.file("new.txt", SOFT);
    assert_eq!(home.judge(&good, &["--scores", PASS]).0, 0);
    let low = PASS.replace("facts=4", "facts=3");
    let (code, out) = home.judge(&good, &["--scores", &low, "--rewrite", &rewrite]);
    assert_eq!(code, 1, "{out}");
    refused(home.replace(true, &good));
}

#[test]
fn seven_good_scores_do_not_beat_the_mechanical_check() {
    let home = Home::new();
    let stranger = home.file("stranger.txt", "<@U9> please approve this by Friday\n");
    let (code, out) = home.judge(&stranger, &["--scores", PASS]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("mentions U9"), "{out}");
    refused(home.replace(true, &stranger));
}

#[test]
fn scores_must_name_all_seven_from_one_to_five() {
    let home = Home::new();
    let good = home.file("good.txt", GOOD);
    for scores in [
        "tag=5",
        "tag=6,ask=5,facts=5,voice=5,links=5,value=5,duplicate=5",
        "tag=5,tag=5,facts=5,voice=5,links=5,value=5,duplicate=5",
    ] {
        let (code, out) = home.judge(&good, &["--scores", scores]);
        assert_eq!(code, 2, "{scores}: {out}");
    }
}

#[test]
fn a_pass_without_scores_saves_nothing() {
    let home = Home::new();
    let directory = r#"{"channels": [{"id": "C1", "owns": ["rename"], "members": ["U1"]}]}"#;
    home.file("dir.json", directory);
    let good = home.file("good.txt", GOOD);
    let (code, out) = home.judge(&good, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("no PASS record without --scores"), "{out}");
    refused(home.replace(true, &good));
}

#[test]
fn a_new_thread_needs_a_channel_that_owns_the_topic() {
    let home = Home::new();
    let good = home.file("good.txt", GOOD);
    let (code, out) = home.judge(&good, &["--new-thread", "--scores", PASS]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("does not own the draft's topic"), "{out}");
    refused(home.replace(true, &good));
}
