//! Issue #3143: a command that saves stops on a file of the wrong shape before
//! it writes, and a command that only shows says which file it cannot read.
//! Synthetic data only.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const NOW: &str = "2026-11-20T09:00:00+00:00";

/// A plain home: the data root in `data`, everything else beside it.
struct Home {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("data");
        fs::create_dir_all(&root).unwrap();
        let home = Self { dir, root };
        home.write(".plaintext", "");
        home.write("settings.yaml", "timezone: UTC\n");
        home
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap()
    }

    /// (exit code, stdout, stderr) of one command at a pinned time.
    fn run(&self, now: &str, args: &[&str]) -> (i32, String, String) {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let out = Command::new(BIN)
            .args(args)
            .current_dir(repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.root),
            )
            .env("CAREERBREW_KEY_FILE", self.dir.path().join("key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", now)
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .output()
            .unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    #[track_caller]
    fn ok(&self, now: &str, args: &[&str]) -> String {
        let (code, said, error) = self.run(now, args);
        assert_eq!(code, 0, "{args:?}: {said}{error}");
        said
    }

    /// A learning project `alpha` with two concepts and one answered card.
    fn project() -> Self {
        let home = Self::new();
        let beside = home.dir.path().to_path_buf();
        // `learn list` asks for a key file, also in a plain home.
        fs::write(beside.join("key"), "synthetic").unwrap();
        let repo = beside.join("toyrepo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("README.md"), "# Toy\nA queue.\n").unwrap();
        let init = Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap();
        assert!(init.success());
        let runbook = beside.join("runbook.md");
        fs::write(&runbook, "Deploy with make ship.\n").unwrap();
        let concepts = beside.join("concepts.yaml");
        let one = |id: &str| {
            format!("  - {{id: {id}, section: core, title: The {id}, cites: [\"doc:runbook\"], questions: [{{bloom: apply, prompt: Why?, answer: Because.}}]}}\n")
        };
        fs::write(
            &concepts,
            format!("concepts:\n{}{}", one("queue"), one("worker")),
        )
        .unwrap();
        let doc = format!("runbook:{}", runbook.display());
        let repo = repo.display().to_string();
        home.ok(
            NOW,
            &[
                "learn",
                "start",
                "alpha",
                "--repo",
                &repo,
                "--doc",
                &doc,
                "--consume",
            ],
        );
        let concepts = concepts.display().to_string();
        home.ok(NOW, &["learn", "concepts", "alpha", &concepts]);
        home.ok(NOW, &answer("correct", "quiz"));
        home
    }
}

fn answer<'a>(result: &'a str, mode: &'a str) -> [&'a str; 12] {
    [
        "learn",
        "answer",
        "alpha",
        "queue",
        "--result",
        result,
        "--confidence",
        "high",
        "--level",
        "apply",
        "--mode",
        mode,
    ]
}

/// Takes the folder's `mode` while `run` works. None when this user can list it
/// anyway (root), so there is nothing to see then.
fn closed<T>(folder: &Path, mode: u32, run: impl FnOnce() -> T) -> Option<T> {
    let before = fs::metadata(folder).unwrap().permissions();
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    let out = fs::read_dir(folder).is_err().then(run);
    fs::set_permissions(folder, before).unwrap();
    out
}

#[test]
fn an_answer_keeps_a_damaged_schedule_file() {
    let home = Home::project();
    let file = "learn/alpha/srs/card-state.json";
    let damaged = format!("[{}]", home.read(file));
    home.write(file, &damaged);

    let (code, said, error) = home.run(NOW, &answer("wrong", "quiz"));

    assert_ne!(code, 0, "{said}{error}");
    assert!(error.contains("card-state.json"), "{said}{error}");
    assert_eq!(home.read(file), damaged);
}

#[test]
fn a_retest_keeps_a_damaged_retest_log() {
    let home = Home::project();
    let file = "learn/alpha/model.json";
    let damaged = r#"{"retests":{"queue":[{"kind":"+1d","due":"2020-01-01T00:00:00+00:00"}]},"retest_log":{"kind":"+7d","result":"correct"}}"#;
    home.write(file, damaged);

    let (code, said, error) = home.run(NOW, &answer("wrong", "retest"));

    assert_ne!(code, 0, "{said}{error}");
    assert!(error.contains("retest_log"), "{said}{error}");
    assert_eq!(home.read(file), damaged);
}

#[test]
fn handoff_show_says_it_cannot_search_the_day_folder() {
    let home = Home::new();
    home.write(
        "day/handoff-2026-11-19.json",
        r#"{"day":"2026-11-19","items":[{"id":"h-00000001","section":"gotchas","text":"Check build"}]}"#,
    );

    let shown = closed(&home.root.join("day"), 0o300, || {
        home.ok(NOW, &["day", "handoff", "show"])
    });

    let Some(shown) = shown else { return };
    assert!(shown.contains("this folder cannot be listed"), "{shown}");
    assert!(!shown.contains("handoff: none"), "{shown}");
}

#[test]
fn priority_show_keeps_the_links_beside_a_damaged_row() {
    let home = Home::new();
    home.write(
        "settings.yaml",
        "timezone: UTC\nproject_priority: [\"billing=*/billing\"]\n",
    );
    home.write(
        "day/2026-11-20.jsonl",
        "{\"id\":\"e1\",\"title\":\"Refactor\"}\n",
    );
    home.write(
        "work/evidence.jsonl",
        "{\"id\":\"e1\",\"url\":\"https://github.com/acme/billing/pull/7\"}\n{}\n",
    );

    let shown = home.ok(NOW, &["work", "priority", "show"]);

    assert!(shown.contains("1 item today"), "{shown}");
    assert!(shown.contains("work/evidence.jsonl"), "{shown}");
    assert!(shown.contains("item 2"), "{shown}");
}

#[test]
fn learn_list_says_it_cannot_count_the_due_cards() {
    let home = Home::project();
    let later = "2027-01-20T09:00:00+00:00";

    let shown = closed(&home.root.join("learn/alpha/srs/decks"), 0o100, || {
        home.ok(later, &["learn", "list"])
    });

    let Some(shown) = shown else { return };
    assert!(shown.contains("cards due not counted"), "{shown}");
    assert!(shown.contains("srs/decks"), "{shown}");
}

#[test]
fn work_tokens_reports_a_damaged_session_registry() {
    let home = Home::new();
    home.write(
        "work/sessions.json",
        r#"{"sessions":[{"id":"project-chat","project":"billing","day":"2026-11-20","started":"2026-11-20T09:00:00+00:00","ended":""}],"claims":{}}"#,
    );

    let shown = home.ok(NOW, &["work", "tokens", "--days", "1"]);

    assert!(shown.contains("work/sessions.json"), "{shown}");
    let (code, said, error) = home.run(NOW, &["work", "tokens", "--days", "1", "--json"]);
    assert_eq!(code, 0, "{said}{error}");
    serde_json::from_str::<serde_json::Value>(&said).unwrap();
    assert!(error.contains("work/sessions.json"), "{error}");
}

#[test]
fn teach_next_names_a_queue_that_is_not_a_list() {
    let home = Home::new();
    home.write(
        "goals.yaml",
        "queue: {id: g, kind: learn, title: Graphs, minutes_per_day: 30}\n",
    );

    let shown = home.ok(NOW, &["teach", "next"]);

    assert!(shown.contains("key queue is not a list"), "{shown}");
}
