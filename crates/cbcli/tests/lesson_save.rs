//! Issue #1205: a lesson saved from a pull-only checkout goes to the private
//! store, and the checkout stays clean. All text here is synthetic.
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const TRACKED: &str = "skills/careerbrew-work-day/LESSONS.md";
const BEFORE: &str = "# Lessons\n\n- 2026-01-02: synthetic old line\n\n## Peer lessons\n\n- [L-work-1] synthetic rule\n";

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new(push_url: &str, role: &str) -> Self {
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(home.data()).unwrap();
        std::fs::write(home.data().join("machine.yaml"), format!("role: {role}\n")).unwrap();
        let file = home.repo().join(TRACKED);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, BEFORE).unwrap();
        home.git(&["init", "-q"]);
        home.git(&["add", TRACKED]);
        home.git(&["commit", "-qm", "synthetic"]);
        home.git(&[
            "remote",
            "add",
            "origin",
            "https://github.example.com/a/b.git",
        ]);
        home.git(&["remote", "set-url", "--push", "origin", push_url]);
        home
    }

    fn base(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    fn data(&self) -> PathBuf {
        self.base().join("data")
    }

    fn repo(&self) -> PathBuf {
        self.base().join("repo")
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.base().join("home"))
            .env("CAREERBREW_HOME", self.data())
            .env("CAREERBREW_NATIVE_REPO", self.repo())
            .env("CAREERBREW_KEY_FILE", self.base().join("key/backup.key"))
            .env("CAREERBREW_ENCRYPT", "on")
            .env("DO_NOT_TRACK", "1");
        command
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self
            .command("git")
            .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
            .arg("-C")
            .arg(self.repo())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// The private lessons file, opened with this home's key.
    fn private_text(&self, path: &Path) -> String {
        let key = std::fs::read_to_string(self.base().join("key/backup.key")).unwrap();
        let sealed = std::fs::read(path).unwrap();
        String::from_utf8(careerbrew_vault::open(Some(key.trim()), &sealed).unwrap()).unwrap()
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = self.command(BIN).args(args).output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    }

    fn lesson(&self, text: &str) -> (i32, String) {
        self.run(&[
            "day", "handoff", "add", "lessons", text, "--skill", "work-day",
        ])
    }

    fn tracked(&self) -> String {
        std::fs::read_to_string(self.repo().join(TRACKED)).unwrap()
    }

    fn private(&self) -> PathBuf {
        self.data().join("lessons/work-day.md")
    }
}

/// The private file is sealed, so no lesson text lies there in the clear.
fn assert_sealed(path: &Path) {
    let raw = std::fs::read(path).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("synthetic lesson"));
}

#[test]
fn a_pull_only_checkout_stays_clean_after_three_lessons() {
    let home = Home::new("DISABLED", "personal");
    for n in 1..=3 {
        let (code, said) = home.lesson(&format!("synthetic lesson {n}"));
        assert_eq!(code, 0, "{said}");
        assert!(said.contains("private store"), "{said}");
        assert!(said.contains("lessons/work-day.md"), "{said}");
    }
    assert_eq!(home.git(&["status", "--porcelain"]), "");
    assert_eq!(home.tracked(), BEFORE);
    assert_sealed(&home.private());
    // A repeat of the second lesson adds nothing and drops nothing.
    let (code, said) = home.lesson("synthetic lesson 2");
    assert_eq!(code, 0, "{said}");
    let kept = home.private_text(&home.private());
    for n in 1..=3 {
        let line = format!("synthetic lesson {n}");
        assert_eq!(kept.matches(&line).count(), 1, "{kept}");
    }
    let repo = home.repo();
    let (code, said) = home.run(&["privacy", "scan", "--repo", repo.to_str().unwrap()]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("0 finding(s)"), "{said}");
}

#[test]
fn corporate_skills_direct_lessons_to_private_storage() {
    let home = Home::new("https://github.example.com/a/b.git", "corporate");
    for skill in ["corporate-setup", "corporate-plugin"] {
        let folder = format!("skills/careerbrew-{skill}");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(&folder);
        let guide = std::fs::read_to_string(source.join("SKILL.md")).unwrap();
        let command = format!(r#"careerbrew day handoff add lessons "<line>" --skill {skill}"#);
        assert!(guide.contains(&command), "{skill}");
        assert!(!guide.contains(&format!("Append one dated line to `{folder}/LESSONS.md`")));

        let target = home.repo().join(folder);
        std::fs::create_dir_all(&target).unwrap();
        let tracked = target.join("LESSONS.md");
        std::fs::write(&tracked, BEFORE).unwrap();
        let (code, said) = home.run(&[
            "day",
            "handoff",
            "add",
            "lessons",
            "synthetic lesson",
            "--skill",
            skill,
        ]);
        assert_eq!(code, 0, "{said}");
        assert_eq!(std::fs::read_to_string(tracked).unwrap(), BEFORE);
        let path = home.data().join(format!("lessons/{skill}.md"));
        assert_sealed(&path);
        let saved = home.private_text(&path);
        assert_eq!(
            saved
                .lines()
                .filter(|line| line.ends_with(": synthetic lesson"))
                .count(),
            1
        );
    }
}

#[test]
fn a_corporate_checkout_keeps_the_lesson_private() {
    let home = Home::new("https://github.example.com/a/b.git", "corporate");
    let (code, said) = home.lesson("synthetic lesson");
    assert_eq!(code, 0, "{said}");
    assert_eq!(home.tracked(), BEFORE);
    assert!(home.private().is_file());
}

#[test]
fn a_checkout_with_push_rights_gets_the_line_once_above_the_peer_rules() {
    let home = Home::new("https://github.example.com/a/b.git", "personal");
    for _ in 0..2 {
        let (code, said) = home.lesson("synthetic lesson");
        assert_eq!(code, 0, "{said}");
        assert!(said.contains(TRACKED), "{said}");
    }
    let text = home.tracked();
    assert_eq!(text.matches("synthetic lesson").count(), 1, "{text}");
    assert!(
        text.find("synthetic lesson") < text.find("## Peer lessons"),
        "{text}"
    );
    assert!(!home.private().exists());
}

/// A hard link sees an in-place write, which empties the file first. A rename
/// over the file leaves the link on the old text.
#[test]
fn the_tracked_file_is_replaced_not_emptied_and_rewritten() {
    let home = Home::new("https://github.example.com/a/b.git", "personal");
    let link = home.base().join("earlier");
    std::fs::hard_link(home.repo().join(TRACKED), &link).unwrap();
    let (code, said) = home.lesson("synthetic lesson");
    assert_eq!(code, 0, "{said}");
    assert!(home.tracked().contains("synthetic lesson"));
    assert_eq!(std::fs::read_to_string(link).unwrap(), BEFORE);
}

/// git reads a relative push URL from the checkout, not from the caller's folder.
#[test]
fn a_relative_push_url_is_read_from_the_checkout() {
    let home = Home::new("../bare.git", "personal");
    std::fs::create_dir_all(home.base().join("bare.git")).unwrap();
    let (code, said) = home.lesson("synthetic lesson");
    assert_eq!(code, 0, "{said}");
    assert!(said.contains(TRACKED), "{said}");
}

#[test]
fn an_unknown_skill_or_another_section_saves_nothing() {
    let home = Home::new("DISABLED", "personal");
    for args in [
        ["add", "lessons", "synthetic lesson", "--skill", "../x"],
        ["add", "gotchas", "synthetic lesson", "--skill", "work-day"],
        ["show", "lessons", "synthetic lesson", "--skill", "work-day"],
    ] {
        let mut all = vec!["day", "handoff"];
        all.extend(args);
        let (code, said) = home.run(&all);
        assert_ne!(code, 0, "{said}");
    }
    assert!(!home.data().join("lessons").exists());
}
