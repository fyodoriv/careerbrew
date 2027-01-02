//! Every case owns its old clone, unrelated public origin, reflogs and
//! recovery bundles. Git is restricted to the local file transport.
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

fn command(dir: &Path, name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_EMAIL", "test@example.com");
    cmd
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = command(dir, "git").args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn write(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

const NOTE: &str = "crates/cbcli/Cargo.toml";

fn tree(dir: &Path, note: &str) {
    write(dir, "Agentfile.yaml", "name: careerbrew\n");
    write(dir, NOTE, note);
    write(dir, ".gitignore", "scratch/\n");
}

fn migrate(dir: &Path, first: &str, code: i32, trace: bool) -> String {
    let home = dir.parent().unwrap();
    let mut cmd = command(dir, "bash");
    if trace {
        cmd.env("GIT_TRACE", home.join("git.trace"));
    }
    let mut child = cmd
        .env("HOME", home)
        .env("CAREERBREW_PUBLIC_ROOT", first)
        .env("CAREERBREW_MIGRATE_SAVE_DIR", home.join("saved"))
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../scripts/migrate-history.sh"
        ))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(90))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("migration timed out");
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

struct World {
    temp: tempfile::TempDir,
    repo: PathBuf,
    first: String,
}

impl World {
    fn new() -> Self {
        Self::fixture(None, true)
    }

    fn fixture(extra: Option<&str>, branches: bool) -> Self {
        Self::checkout(extra, branches, branches)
    }

    fn checkout(extra: Option<&str>, branches: bool, stashes: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        git(home, &["init", "-q", "-b", "main", "old"]);
        let old = home.join("old");
        tree(&old, "old 1");
        write(&old, "journal.md", "old journal\n");
        git(
            &old,
            &["add", "Agentfile.yaml", NOTE, "journal.md", ".gitignore"],
        );
        git(&old, &["commit", "-qm", "old 1"]);
        write(&old, NOTE, "old 2");
        git(&old, &["commit", "-qam", "old 2"]);
        git(home, &["clone", "-q", "--bare", "old", "old.git"]);
        git(home, &["clone", "-q", "old.git", "clone"]);
        let repo = home.join("clone");
        if branches {
            git(&repo, &["switch", "-q", "-c", "feature"]);
            write(&repo, NOTE, "feature work");
            git(&repo, &["commit", "-qam", "feature work"]);
            git(&repo, &["branch", "topic/with-slash"]);
            git(&repo, &["tag", "v-old"]);
            git(&repo, &["switch", "-q", "main"]);
        }
        if stashes {
            for text in ["stashed edit 1", "stashed edit 2"] {
                write(&repo, NOTE, text);
                git(&repo, &["stash", "-q"]);
            }
        }
        git(home, &["init", "-q", "-b", "main", "public"]);
        let public = home.join("public");
        tree(&public, "public 1");
        git(&public, &["add", "Agentfile.yaml", NOTE, ".gitignore"]);
        if let Some(name) = extra {
            write(&public, name, "public default\n");
            git(&public, &["add", "--", name]);
        }
        git(&public, &["commit", "-qm", "Initial public release"]);
        git(home, &["clone", "-q", "--bare", "public", "new.git"]);
        git(
            &repo,
            &[
                "remote",
                "set-url",
                "origin",
                home.join("new.git").to_str().unwrap(),
            ],
        );
        let first = git(&public, &["rev-parse", "HEAD"]);
        Self { temp, repo, first }
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.repo, args)
    }
    fn rev(&self, name: &str) -> String {
        self.git(&["rev-parse", name])
    }
    fn run(&self, code: i32) -> String {
        migrate(&self.repo, &self.first, code, false)
    }
    fn saved(&self) -> PathBuf {
        self.temp.path().join("saved")
    }
    fn bundle(&self) -> PathBuf {
        let files: Vec<_> = fs::read_dir(self.saved())
            .unwrap()
            .map(|r| r.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "bundle"))
            .collect();
        assert_eq!(files.len(), 1);
        assert!(files[0]
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("pre-public-"));
        files[0].clone()
    }
    fn heads(&self) -> String {
        self.git(&["bundle", "list-heads", self.bundle().to_str().unwrap()])
    }
    fn public_only(&self) {
        for name in self
            .git(&[
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads/",
                "refs/tags/",
            ])
            .split_whitespace()
        {
            assert_eq!(
                self.git(&["rev-list", "--max-parents=0", name]),
                self.first,
                "{name}"
            );
        }
    }
    // Model a checkout that already moved to public main. The former
    // branch tip remains in the main reflog without replaying commits.
    fn moved_main(&self) -> String {
        let old = self.rev("main");
        self.git(&["fetch", "-q", "origin", "main"]);
        self.git(&["switch", "-q", "--detach", "origin/main"]);
        self.git(&["update-ref", "refs/heads/main", "origin/main", &old]);
        self.git(&["switch", "-q", "main"]);
        assert_eq!(self.rev("main"), self.first);
        old
    }
    fn linked(&self, name: &str, body: &str) -> impl FnOnce() {
        // The outside copy witnesses both the file identity and its bytes.
        let witness = self.temp.path().join("witness");
        let local = self.repo.join(name);
        fs::create_dir_all(local.parent().unwrap()).unwrap();
        fs::write(&witness, body).unwrap();
        fs::hard_link(&witness, &local).unwrap();
        let expected = body.to_owned();
        move || {
            assert_eq!(
                local.symlink_metadata().unwrap().ino(),
                witness.metadata().unwrap().ino()
            );
            assert_eq!(fs::read_to_string(witness).unwrap(), expected);
        }
    }
    fn unchanged_on_repeat(&self) {
        let before = self.git(&["for-each-ref"]);
        let bundle = self.bundle();
        let message = self.run(0);
        assert!(
            message.contains("already on the public history") && !message.contains("recovered"),
            "{message}"
        );
        assert_eq!(before, self.git(&["for-each-ref"]));
        assert_eq!(bundle, self.bundle());
    }
}

#[test]
fn migrate_checkouts_before_and_after_the_rust_workspace() {
    for legacy in [true, false] {
        let w = World::checkout(None, false, false);
        if legacy {
            fs::create_dir_all(w.repo.join("src/careerbrew")).unwrap();
            w.git(&["mv", NOTE, "src/careerbrew/README.md"]);
            w.git(&["commit", "-qm", "legacy layout"]);
        }
        w.run(0);
        assert_eq!(w.rev("HEAD"), w.first);
    }
}

#[test]
fn keep_branches_tag_stashes_and_local_file() {
    let w = World::new();
    let keep = w.linked("scratch/fixture.txt", "untouched\n");
    let old = w.rev("main");
    let feature = w.rev("feature");
    let stash = w.rev("refs/stash");
    let older = w.rev("stash@{1}");
    w.run(0);
    assert_eq!(w.rev("HEAD"), w.first);
    assert_eq!(w.git(&["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(
        w.git(&["rev-parse", "--abbrev-ref", "main@{u}"]),
        "origin/main"
    );
    assert_eq!(fs::read_to_string(w.repo.join(NOTE)).unwrap(), "public 1");
    assert!(!w.repo.join("journal.md").exists());
    keep();
    assert_eq!(
        w.git(&["for-each-ref", "--format=%(refname)", "refs/heads/"]),
        "refs/heads/main"
    );
    assert_eq!(w.rev("refs/pre-public/main"), old);
    assert_eq!(w.rev("refs/pre-public/feature"), feature);
    assert_eq!(w.rev("refs/pre-public/topic/with-slash"), feature);
    assert!(w.git(&["for-each-ref", "refs/tags/"]).is_empty());
    assert_eq!(w.rev("refs/pre-public-tags/v-old"), feature);
    assert_eq!(w.rev("refs/stash"), stash);
    let heads = w.heads();
    for id in [old, feature, stash, older] {
        assert!(heads.contains(&id));
    }
    w.unchanged_on_repeat();
}

#[test]
fn failing_checkout_hook_leaves_no_old_branches() {
    let w = World::new();
    w.git(&["switch", "-q", "feature"]);
    let hook = w.repo.join(".git/hooks/post-checkout");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    w.run(0);
    assert_eq!(w.rev("HEAD"), w.first);
    w.public_only();
}

#[test]
fn rerun_parks_remaining_branch_and_preserves_mixed_roots() {
    let w = World::checkout(None, true, false);
    let old = w.moved_main();
    w.git(&["branch", "kept-old", &old]);
    w.run(0);
    w.public_only();
    assert_eq!(w.rev("refs/pre-public/kept-old"), old);
    let w = World::new();
    w.git(&["fetch", "-q", "origin", "main"]);
    w.git(&["switch", "-q", "-c", "mixed"]);
    w.git(&[
        "merge",
        "-q",
        "--allow-unrelated-histories",
        "-X",
        "ours",
        "-m",
        "mix",
        "origin/main",
    ]);
    let mixed = w.rev("mixed");
    w.run(0);
    w.public_only();
    assert_eq!(w.rev("refs/pre-public/mixed"), mixed);
}

#[test]
fn refuse_collisions_with_files_directories_and_unusual_paths() {
    for (incoming, name, rule) in [
        ("local.cfg", "local.cfg", "local.cfg\n"),
        ("cfg/a.txt", "cfg", "cfg\n"),
        ("q\"uote\ttab.txt", "q\"uote\ttab.txt", "q*\n"),
    ] {
        let w = World::fixture(Some(incoming), true);
        write(&w.repo, ".git/info/exclude", rule);
        let keep = w.linked(name, "local fixture\n");
        let msg = w.run(1);
        assert!(msg.contains("in the way"), "{msg}");
        if name == "local.cfg" {
            assert!(msg.contains(name));
        }
        assert_ne!(w.rev("HEAD"), w.first);
        keep();
    }
}

#[test]
fn keep_unpublished_public_main_and_protect_its_files() {
    for collision in [false, true] {
        let w = World::checkout(None, true, false);
        w.git(&["fetch", "-q", "origin", "main"]);
        w.git(&["branch", "-m", "main", "old-main"]);
        w.git(&["switch", "-q", "-c", "main", "origin/main"]);
        let path = if collision { "local.cfg" } else { NOTE };
        write(&w.repo, path, "new local work");
        w.git(&["add", path]);
        w.git(&["commit", "-qm", "local work"]);
        let local = w.rev("main");
        w.git(&["switch", "-q", "old-main"]);
        if collision {
            write(&w.repo, ".git/info/exclude", "local.cfg\n");
            let keep = w.linked("local.cfg", "local fixture\n");
            assert!(w.run(1).contains("in the way"));
            keep();
        } else {
            w.run(0);
            assert_eq!(w.git(&["symbolic-ref", "--short", "HEAD"]), "main");
            w.public_only();
        }
        assert_eq!(w.rev("main"), local);
    }
}

#[test]
fn retry_after_index_lock_copies_stashes_only_once() {
    let w = World::new();
    let lock = w.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    w.run(1);
    fs::remove_file(lock).unwrap();
    w.run(0);
    assert_eq!(
        w.git(&[
            "for-each-ref",
            "--format=%(refname)",
            "refs/pre-public-stash/"
        ])
        .lines()
        .count(),
        2
    );
}

#[test]
fn refuse_detached_head_and_unsaved_changes() {
    let w = World::new();
    w.git(&["switch", "-q", "--detach"]);
    assert!(w.run(1).contains("detached"));
    assert!(!w.saved().exists());
    let w = World::new();
    write(&w.repo, NOTE, "unsaved edit");
    let refs = || {
        w.git(&[
            "for-each-ref",
            "refs/heads",
            "refs/stash",
            "refs/pre-public",
        ])
    };
    let before = refs();
    assert!(w.run(1).contains("uncommitted changes"));
    assert_eq!(before, refs());
    assert_eq!(
        fs::read_to_string(w.repo.join(NOTE)).unwrap(),
        "unsaved edit"
    );
    assert!(!w.saved().exists());
}

#[test]
fn refuse_linked_old_checkout_wrong_origin_or_wrong_project() {
    let w = World::new();
    w.git(&["worktree", "add", "-q", "../side", "feature"]);
    assert!(w.run(1).contains("linked worktree"));
    assert_ne!(w.rev("HEAD"), w.first);
    let w = World::new();
    let wrong = "0".repeat(40);
    assert!(
        migrate(&w.repo, &wrong, 1, false).contains("does not start at the public first commit")
    );
    assert_ne!(w.rev("HEAD"), w.first);
    git(w.temp.path(), &["init", "-q", "-b", "main", "other"]);
    assert!(migrate(&w.temp.path().join("other"), &wrong, 2, false)
        .contains("not a careerbrew checkout"));
}

#[test]
fn recover_and_bundle_reflog_only_tip_even_with_public_worktree() {
    for linked in [false, true] {
        let w = World::fixture(None, false);
        let old = w.moved_main();
        if linked {
            w.git(&[
                "worktree",
                "add",
                "-q",
                "-b",
                "side",
                "../side",
                "origin/main",
            ]);
        }
        let msg = w.run(0);
        assert!(!msg.contains("linked worktree"));
        assert!(
            msg.contains("recovered old main tip from the reflog"),
            "{msg}"
        );
        assert!(
            msg.contains("and 1 old tip(s) from the reflog to refs/pre-public/"),
            "{msg}"
        );
        assert_eq!(w.rev("refs/pre-public/main"), old);
        assert_eq!(w.rev("main"), w.first);
        w.public_only();
        assert!(w.heads().contains(&old));
        w.unchanged_on_repeat();
    }
}

#[test]
fn old_branch_reset_keeps_its_newer_tip() {
    let w = World::fixture(None, false);
    let base = w.rev("main");
    w.git(&["switch", "-q", "-c", "work"]);
    write(&w.repo, NOTE, "newer work");
    w.git(&["commit", "-qam", "newer work"]);
    let lost = w.rev("work");
    w.git(&["reset", "-q", "--hard", "HEAD~1"]);
    w.git(&["switch", "-q", "main"]);
    let msg = w.run(0);
    assert!(msg.contains("from the reflog"), "{msg}");
    assert_eq!(w.rev("refs/pre-public/work"), base);
    assert_eq!(w.rev("refs/pre-public/work-reflog"), lost);
    assert!(w.heads().contains(&lost));
    w.unchanged_on_repeat();
}

#[test]
fn an_old_branch_with_the_recovered_name_does_not_replace_the_tip() {
    let w = World::fixture(None, false);
    w.git(&["switch", "-q", "-c", "work-reflog"]);
    write(&w.repo, NOTE, "other work");
    w.git(&["commit", "-qam", "other work"]);
    let other = w.rev("work-reflog");
    w.git(&["switch", "-q", "-c", "work", "main"]);
    write(&w.repo, NOTE, "newer work");
    w.git(&["commit", "-qam", "newer work"]);
    let lost = w.rev("work");
    w.git(&["reset", "-q", "--hard", "HEAD~1"]);
    w.git(&["switch", "-q", "main"]);
    w.run(0);
    assert_eq!(w.rev("refs/pre-public/work-reflog"), lost);
    let parked = w.git(&["for-each-ref", "--points-at", &other, "refs/pre-public/"]);
    assert!(parked.contains("refs/pre-public/work-reflog-"), "{parked}");
    w.unchanged_on_repeat();
}

#[test]
fn deleted_branch_tip_is_named_as_not_looked_at() {
    let w = World::fixture(None, false);
    w.git(&["switch", "-q", "-c", "gone"]);
    write(&w.repo, NOTE, "deleted work");
    w.git(&["commit", "-qam", "deleted work"]);
    let lost = w.rev("gone");
    w.git(&["switch", "-q", "main"]);
    w.git(&["branch", "-q", "-D", "gone"]);
    for _ in 0..2 {
        let msg = w.run(0);
        assert!(msg.contains("not looked at: the HEAD reflog"), "{msg}");
    }
    assert!(w
        .git(&["for-each-ref", "--contains", &lost, "refs/"])
        .is_empty());
    // The script deletes nothing: the commit is still there to pick up.
    assert!(w.git(&["reflog", "--format=%H"]).contains(&lost));
}

#[test]
fn recovered_tip_never_overwrites_an_earlier_parked_ref() {
    let w = World::fixture(None, false);
    let parked = w.rev("main~1");
    w.git(&["update-ref", "refs/pre-public/main", &parked]);
    let old = w.moved_main();
    w.run(0);
    assert_eq!(w.rev("refs/pre-public/main"), parked);
    assert_eq!(w.rev("refs/pre-public/main-reflog"), old);
}

#[test]
fn parked_parent_preserves_nested_tip_under_alternate_ref() {
    let w = World::fixture(None, false);
    let parked = w.rev("main~1");
    w.git(&["update-ref", "refs/pre-public/a", &parked]);
    let old = w.moved_main();
    w.git(&["branch", "-m", "a/b"]);
    w.run(0);
    assert_eq!(w.rev("refs/pre-public/a"), parked);
    let name = w.git(&[
        "for-each-ref",
        "--format=%(refname)",
        "refs/pre-public-reflog/",
    ]);
    assert_eq!(name.lines().count(), 1);
    assert_eq!(w.rev(&name), old);
    assert_eq!(
        w.git(&["bundle", "list-heads", w.bundle().to_str().unwrap(), &name]),
        format!("{old} {name}")
    );
    w.unchanged_on_repeat();
}

#[test]
fn public_only_reflog_needs_at_most_eight_root_walks() {
    let w = World::new();
    git(w.temp.path(), &["clone", "-q", "new.git", "fresh"]);
    let fresh = w.temp.path().join("fresh");
    for i in 0..24 {
        git(
            &fresh,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                &format!("public change {i}"),
            ],
        );
    }
    let msg = migrate(&fresh, &w.first, 0, true);
    assert!(
        msg.contains("already on the public history. Nothing to do.") && !msg.contains("recovered"),
        "{msg}"
    );
    assert!(git(&fresh, &["for-each-ref", "refs/pre-public/"]).is_empty());
    assert!(!w.saved().exists());
    let trace = fs::read_to_string(w.temp.path().join("git.trace")).unwrap();
    let walks = trace
        .lines()
        .filter(|line| line.contains("built-in: git rev-list --max-parents=0"))
        .count();
    assert!((1..=8).contains(&walks), "{walks}");
}
