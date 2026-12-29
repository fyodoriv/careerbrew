//! Which files are sealed, through the native binary (issue #423): research
//! logs, replay checkouts, a missing key and the checkup warning.
//! Synthetic data only.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::{atomic::StoreError, canon::Canon, store::Store};
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

struct Home {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    key: PathBuf,
}

fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(base.join("home")).unwrap();
    let key = base.join("key/backup.key");
    careerbrew_vault::synthetic::key_for_data(&root, &key, true).unwrap();
    Home {
        _dir: dir,
        base,
        root,
        key,
    }
}

impl Home {
    /// What `data decrypt` leaves behind: encryption is off.
    fn encryption_off(&self) {
        std::fs::write(self.root.join(careerbrew_vault::bulk::MARKER), "off\n").unwrap();
    }

    /// Runs the binary: exit code and output.
    fn run(&self, args: &[&str]) -> (Option<i32>, String) {
        self.run_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), args)
    }

    /// `run` for the careerbrew checkout at `repo`.
    fn run_in(&self, repo: &Path, args: &[&str]) -> (Option<i32>, String) {
        let done = self
            .command_in(Command::new(BIN), repo)
            .args(args)
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&done.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&done.stderr));
        (done.status.code(), text)
    }

    fn command_in(&self, mut command: Command, repo: &Path) -> Command {
        command
            .current_dir(repo)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.base.join("home"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.root),
            )
            .env("CAREERBREW_NATIVE_REPO", repo.canonicalize().unwrap())
            .env("CAREERBREW_KEY_FILE", &self.key)
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
            .env("TZ", "UTC")
            .env("DO_NOT_TRACK", "1");
        command
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, text) = self.run(args);
        assert_eq!(code, Some(0), "{args:?}: {text}");
        text
    }

    fn read(&self, path: &Path) -> String {
        let key = std::fs::read_to_string(&self.key).unwrap();
        let keys = move |_: bool| Ok::<_, StoreError>(key.trim().to_owned());
        Store::new(&self.root, true, &keys)
            .read_text(path, None, false)
            .unwrap()
            .unwrap()
    }

    fn write(&self, path: &Path, text: &str) {
        let key = std::fs::read_to_string(&self.key).unwrap();
        let keys = move |_: bool| Ok::<_, StoreError>(key.trim().to_owned());
        Store::new(&self.root, true, &keys)
            .write_text(path, text)
            .unwrap();
    }

    fn memory_of(&self, name: &str) -> String {
        let keys = |_: bool| Ok::<_, StoreError>(String::new());
        let text = self.read(&self.root.join("work/projects.yaml"));
        let plain = self.base.join("projects.yaml");
        std::fs::write(&plain, text).unwrap();
        let all = Store::new(&self.base, false, &keys)
            .read_yaml(&plain, Canon::Null, false)
            .unwrap();
        let text_of = |value: &Canon, key: &str| match value {
            Canon::Map(items) => items
                .iter()
                .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
                .map(|(_, v)| v.clone()),
            _ => None,
        };
        let records = text_of(&all, "projects").unwrap();
        match text_of(&text_of(&records, name).unwrap(), "memory") {
            Some(Canon::Str(memory)) => memory,
            other => panic!("{name}: {other:?}"),
        }
    }
}

fn sealed(path: &Path) -> bool {
    std::fs::read(path)
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC)
}

fn folder(path: &Path) -> String {
    std::fs::create_dir_all(path).unwrap();
    format!("{}/", path.display())
}

#[test]
fn a_research_log_inside_the_data_root_is_sealed() {
    let home = home();
    let notes = home.root.join("work/synthetic-notes");
    // `add --memory` and `memory` both start the log.
    home.ok(&[
        "work",
        "project",
        "add",
        "first",
        "--memory",
        &folder(&notes),
    ]);
    home.ok(&["work", "project", "add", "second"]);
    home.ok(&["work", "project", "memory", "second", &folder(&notes)]);
    for name in ["first", "second"] {
        let log = notes.join(format!("{name}-research-log.md"));
        assert_eq!(home.memory_of(name), log.to_str().unwrap());
        assert!(sealed(&log), "{name}");
        assert!(home
            .read(&log)
            .starts_with(&format!("# {name} research log")));
    }
    let status = home.ok(&["data", "status"]);
    assert!(!status.contains("still plaintext"), "{status}");
}

#[test]
fn an_existing_log_is_kept_and_an_outside_log_is_plain() {
    let home = home();
    let inside = home.root.join("work/notes");
    let old = inside.join("synthetic-research-log.md");
    std::fs::create_dir_all(&inside).unwrap();
    home.write(&old, "existing synthetic note");
    let before = std::fs::read(&old).unwrap();
    home.ok(&["work", "project", "add", "synthetic"]);
    home.ok(&["work", "project", "memory", "synthetic", &folder(&inside)]);
    assert_eq!(std::fs::read(&old).unwrap(), before);

    let outside = home.base.join("external");
    home.ok(&["work", "project", "memory", "synthetic", &folder(&outside)]);
    let log = std::fs::read_to_string(outside.join("synthetic-research-log.md")).unwrap();
    assert!(log.starts_with("# synthetic research log"), "{log}");
}

#[test]
fn an_unknown_project_starts_no_log() {
    let home = home();
    let notes = home.root.join("work/notes");
    let (code, text) = home.run(&["work", "project", "memory", "nope", &folder(&notes)]);
    assert_ne!(code, Some(0), "{text}");
    assert!(!notes.join("nope-research-log.md").exists());
}

#[test]
fn a_research_log_stays_plain_when_encryption_is_off() {
    let home = home();
    home.encryption_off();
    let notes = home.root.join("work/notes");
    home.ok(&[
        "work",
        "project",
        "add",
        "synthetic",
        "--memory",
        &folder(&notes),
    ]);
    let log = std::fs::read_to_string(notes.join("synthetic-research-log.md")).unwrap();
    assert!(log.starts_with("# synthetic research log"), "{log}");
}

/// A PR replay checkout under the data root: Git needs its files plain.
fn checkout(home: &Home) -> (PathBuf, [PathBuf; 3]) {
    let checkout = home.root.join("learn/synthetic/replay/7");
    std::fs::create_dir_all(checkout.join(".git")).unwrap();
    let files = [
        checkout.join("example.py"),
        checkout.join(".git/config"),
        checkout.join(".git/HEAD"),
    ];
    (checkout, files)
}

#[test]
fn a_replay_checkout_is_not_counted_or_rewritten() {
    let home = home();
    let (checkout, files) = checkout(&home);
    for (file, text) in files
        .iter()
        .zip(["value = 1\n", "[core]\n", "ref: refs/heads/main\n"])
    {
        std::fs::write(file, text).unwrap();
    }
    let read = || {
        files
            .iter()
            .map(|f| std::fs::read(f).unwrap())
            .collect::<Vec<_>>()
    };
    let before = read();
    let metadata = checkout.parent().unwrap().join("7.json");
    home.write(&metadata, "{\"state\": \"synthetic\"}");

    let status = home.ok(&["data", "status"]);
    assert!(!status.contains("still plaintext"), "{status}");
    let encrypted = home.ok(&["data", "encrypt"]);
    assert!(encrypted.starts_with("encrypted 0 file(s)"), "{encrypted}");
    assert_eq!(read(), before);
    assert!(sealed(&metadata));
    home.ok(&["data", "decrypt", "--yes"]);
    assert_eq!(read(), before);
    assert_eq!(
        std::fs::read_to_string(&metadata).unwrap(),
        "{\"state\": \"synthetic\"}"
    );
}

#[test]
fn bulk_transitions_keep_plain_logs_and_restore_data_bytes() {
    let home = home();
    let files = [
        ("jobs/example.json", "{\"synthetic\": 1}\n", true),
        ("logs/events.jsonl", "{}\n", false),
        ("out/summary.md", "Synthetic report\n", false),
    ];
    for (rel, text, _) in files {
        let path = home.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    for (args, encrypting) in [
        (&["data", "encrypt"][..], true),
        (&["data", "decrypt", "--yes"][..], false),
        (&["data", "encrypt"][..], true),
    ] {
        home.ok(args);
        for (rel, text, sealable) in files {
            let path = home.root.join(rel);
            assert_eq!(sealed(&path), sealable && encrypting, "{rel}");
            assert_eq!(home.read(&path), text, "{rel}");
        }
    }
}

#[test]
fn decrypt_recovers_a_replay_that_was_sealed_before() {
    let home = home();
    let (checkout, [code, _, head]) = checkout(&home);
    let key = std::fs::read_to_string(&home.key).unwrap();
    let plain: [(&Path, &[u8]); 2] = [(&code, b"value = 1\n"), (&head, b"ref: refs/heads/main\n")];
    for (path, bytes) in plain {
        std::fs::write(path, careerbrew_vault::seal(key.trim(), bytes).unwrap()).unwrap();
    }
    let files = || {
        let mut paths = Vec::new();
        for folder in [checkout.clone(), checkout.join(".git")] {
            paths.extend(
                std::fs::read_dir(folder)
                    .unwrap()
                    .map(|e| e.unwrap().path()),
            );
        }
        paths.sort();
        paths
    };
    let before = files();
    home.ok(&["data", "decrypt", "--yes"]);
    assert_eq!(files(), before);
    for (path, bytes) in plain {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

// Per-record locking left extra files beside every converted record.
#[test]
fn conversion_adds_only_the_mode_lock_and_plaintext_marker() {
    fn list(root: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                list(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let home = home();
    let (_, files) = checkout(&home);
    for file in files {
        std::fs::write(file, "synthetic").unwrap();
    }
    let key = std::fs::read_to_string(&home.key).unwrap();
    for rel in [
        "goals.yaml",
        "work/feed/events.jsonl",
        "work/agents/events.jsonl",
        "day/inbox.json",
        "Encryption",
        "work/evidence.jsonl",
    ] {
        let path = home.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, careerbrew_vault::seal(key.trim(), b"{}\n").unwrap()).unwrap();
    }
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&home.root, &home.key, create);
    let store = careerbrew_vault::store::Store::new(&home.root, true, &keys);
    let inventory = || {
        let mut paths = Vec::new();
        list(&home.root, &mut paths);
        paths.sort();
        paths
    };
    let mut expected = inventory();
    careerbrew_vault::bulk::decrypt_all(&store).unwrap();
    expected.push(home.root.join(".plaintext"));
    expected.push(home.root.join(".encryption.lock"));
    expected.sort();
    assert_eq!(inventory(), expected);
    careerbrew_vault::bulk::encrypt_all(&store).unwrap();
    expected.retain(|p| !p.ends_with(".plaintext"));
    assert_eq!(inventory(), expected);
}

#[test]
fn a_missing_key_for_a_sealed_replay_is_not_replaced() {
    let home = home();
    let (_, [_, _, head]) = checkout(&home);
    let key = std::fs::read_to_string(&home.key).unwrap();
    std::fs::write(
        &head,
        careerbrew_vault::seal(key.trim(), b"ref: refs/heads/main\n").unwrap(),
    )
    .unwrap();
    // The starting home is an input too. Sign it while the key can open it.
    let signed = oracle::snapshot(
        &home.root,
        &home.key,
        |text| text.replace(home.base.to_str().unwrap(), "<base>"),
        |_, text| text,
    );
    std::fs::remove_file(&home.key).unwrap();
    let before = std::fs::read(&head).unwrap();
    let repo = common::repo();
    let observe = |command, python| {
        let mut files = Vec::new();
        common::walk(&home.root, &home.root, &mut files);
        files.sort();
        let log = home.root.join("logs/events.jsonl");
        let mut command = home.command_in(command, &repo);
        if python {
            command.env("CAREERBREW_NATIVE", "off");
        }
        let out = command
            .args(["data", "decrypt", "--yes"])
            .env("CAREERBREW_EVENTS", "on")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("restore the key"));
        assert_eq!(std::fs::read(&head).unwrap(), before);
        assert!(!home.key.exists());
        let events: Vec<_> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(common::normalize)
            .collect();
        std::fs::remove_file(log).unwrap();
        let text = |bytes: Vec<u8>| {
            String::from_utf8(bytes)
                .unwrap()
                .replace(home.base.to_str().unwrap(), "<base>")
        };
        let mut after = Vec::new();
        common::walk(&home.root, &home.root, &mut after);
        after.sort();
        assert_eq!(after, files);
        serde_json::json!([text(out.stdout), text(out.stderr), events])
    };
    let inputs = serde_json::json!(["data decrypt --yes", signed]);
    let want = oracle::answer("missing-key", inputs, || {
        let mut python = Command::new(repo.join(".venv/bin/python"));
        python.args(["-m", "careerbrew"]);
        observe(python, true)
    });
    assert_eq!(observe(Command::new(BIN), false), want);
}

/// A checkout with a built web app and nothing to scan, so that the only
/// row of `checkup` that can fail is the one under test.
fn passing_checkout(base: &Path) -> PathBuf {
    let repo = base.join("checkout");
    std::fs::create_dir_all(repo.join("web/src")).unwrap();
    std::fs::create_dir_all(repo.join("web/dist")).unwrap();
    for name in ["package-lock.json", "index.html", "package.json"] {
        std::fs::write(repo.join("web").join(name), "{}\n").unwrap();
    }
    // The bundle is written last, so no source is newer than it.
    std::fs::write(repo.join("web/dist/index.html"), "built\n").unwrap();
    let init = Command::new("git")
        .args(["init", "--quiet", "--template="])
        .arg(&repo)
        .status()
        .unwrap();
    assert!(init.success());
    repo
}

#[test]
fn checkup_reports_plaintext_only_when_encryption_is_on() {
    const NAME: &str = "SYNTHETIC-PRIVATE-NAME";
    for (state, warns) in [("plaintext", true), ("sealed", false), ("off", false)] {
        let home = home();
        let path = home.root.join("work").join(NAME).join("record.txt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if state == "sealed" {
            home.write(&path, "synthetic value");
        } else {
            std::fs::write(&path, "synthetic value").unwrap();
        }
        if state == "off" {
            home.encryption_off();
        }
        let repo = passing_checkout(&home.base);
        let (code, mut text) = home.run_in(&repo, &["checkup", "--offline"]);
        assert_eq!(code, Some(i32::from(warns)), "{state}: {text}");
        // The run page's summary file holds the same rows and fixes.
        let mut blockers: Option<Vec<serde_json::Value>> = None;
        for page in std::fs::read_dir(home.root.join("out/reports")).unwrap() {
            let page = page.unwrap().path();
            if page.extension().is_some_and(|ext| ext == "json") {
                let saved = std::fs::read_to_string(page).unwrap();
                let summary: serde_json::Value = serde_json::from_str(&saved).unwrap();
                if let Some(items) = summary["blockers"].as_array() {
                    blockers.get_or_insert_default().extend(items.clone());
                }
                text.push_str(&saved);
            }
        }
        let blockers = blockers.expect("the saved report lists its blockers");
        assert!(text.contains("data encryption ("), "{state}: {text}");
        assert!(!text.contains(NAME), "{state}: {text}");
        assert_eq!(
            blockers
                .iter()
                .any(|item| item["command"] == "careerbrew data encrypt"),
            warns,
            "{state}: {blockers:?}"
        );
    }
}

/// A folder alias that resolves inside the vault must still seal the log.
#[test]
fn existing_folder_aliases_keep_the_log_sealed() {
    let home = home();
    let notes = home.root.join("work/notes");
    std::fs::create_dir_all(&notes).unwrap();
    home.ok(&["work", "project", "add", "synthetic"]);
    let link = home.base.join("link");
    std::os::unix::fs::symlink(&notes, &link).unwrap();
    let dotted = format!("{}/work/../work/notes/", home.root.display());
    home.ok(&["work", "project", "memory", "synthetic", &dotted]);
    home.ok(&[
        "work",
        "project",
        "add",
        "other",
        "--memory",
        link.to_str().unwrap(),
    ]);

    for name in ["synthetic", "other"] {
        let file = notes.join(format!("{name}-research-log.md"));
        assert!(sealed(&file), "{name}");
        assert!(home
            .read(&file)
            .starts_with(&format!("# {name} research log\n")));
    }
    assert_eq!(
        home.memory_of("synthetic"),
        format!("{dotted}synthetic-research-log.md")
    );
    assert_eq!(
        home.memory_of("other"),
        format!("{}/other-research-log.md", link.display())
    );
}

/// The missing target of a folder symlink must not be created by Rust.
#[test]
fn a_dangling_folder_alias_leaves_the_project_and_target_unwritten() {
    let home = home();
    home.ok(&["work", "project", "add", "synthetic"]);
    let target = home.root.join("work/missing");
    let link = home.base.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let folder = format!("{}/", link.display());
    let records = home.root.join("work/projects.yaml");
    let before = std::fs::read(&records).unwrap();
    for args in [
        &["work", "project", "memory", "synthetic", &folder][..],
        &["work", "project", "add", "other", "--memory", &folder],
    ] {
        let (code, text) = home.run(args);
        assert_eq!(code, Some(64), "{args:?}: {text}");
    }
    assert_eq!(std::fs::read(&records).unwrap(), before);
    assert!(!target.exists());
}

/// A relative folder is read from the current one (#2099).
#[test]
fn a_relative_folder_is_made_and_saved_as_typed() {
    let home = home();
    let repo = passing_checkout(&home.base);
    let (code, text) = home.run_in(&repo, &["work", "project", "add", "demo"]);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = home.run_in(&repo, &["work", "project", "memory", "demo", "notes/"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(repo.join("notes/demo-research-log.md").is_file());
    // Typed from inside the data root, the log is sealed.
    let work = home.root.join("work");
    std::fs::create_dir_all(work.join("synthetic-notes")).unwrap();
    let done = home
        .command_in(Command::new(BIN), &repo)
        .current_dir(&work)
        .args(["work", "project", "memory", "demo", "synthetic-notes/"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    assert!(sealed(&work.join("synthetic-notes/demo-research-log.md")));
}

/// Python makes the log under the project lock, so a lock that cannot be
/// opened leaves no log behind.
#[test]
fn no_log_is_started_without_the_project_lock() {
    let home = home();
    home.ok(&["work", "project", "add", "demo"]);
    let lock = home.root.join("work/.projects.yaml.lock");
    if lock.exists() {
        std::fs::remove_file(&lock).unwrap();
    }
    std::fs::create_dir(&lock).unwrap();
    let notes = home.base.join("notes");
    let path = folder(&notes);
    for args in [
        ["work", "project", "memory", "demo", path.as_str()].as_slice(),
        &["work", "project", "add", "other", "--memory", path.as_str()],
    ] {
        let (code, text) = home.run(args);
        assert_eq!(code, Some(64), "{args:?}: {text}");
    }
    assert_eq!(std::fs::read_dir(&notes).unwrap().count(), 0);
}

#[test]
fn a_home_relative_folder_in_the_data_root_keeps_the_log_sealed() {
    let home = home();
    let notes = home.root.join("work/notes");
    std::fs::create_dir_all(&notes).unwrap();
    home.ok(&["work", "project", "add", "synthetic"]);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let done = home
        .command_in(Command::new(BIN), &repo)
        .env("HOME", &home.root)
        .args(["work", "project", "memory", "synthetic", "~/work/notes/"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    assert!(sealed(&notes.join("synthetic-research-log.md")));
}

#[test]
fn a_memory_index_is_refused_and_no_log_is_started() {
    let home = home();
    let notes = home.root.join("work/notes");
    std::fs::create_dir_all(&notes).unwrap();
    home.ok(&["work", "project", "add", "synthetic"]);
    let index = format!("{}/MEMORY.md", notes.display());
    let (code, text) = home.run(&["work", "project", "memory", "synthetic", &index]);
    assert!(matches!(code, Some(code) if code != 0), "{code:?}: {text}");
    assert!(text.contains("memory index"), "{text}");
    assert_eq!(std::fs::read_dir(&notes).unwrap().count(), 0);
}
