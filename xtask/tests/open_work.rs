use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    fs::create_dir(root.join("scripts")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("scripts/open-work.sh"),
        root.join("scripts/open-work.sh"),
    )
    .unwrap();
    let gh = root.join("scripts/gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
case "$*" in
  "auth status") exit 0 ;;
  "api user --jq .login") echo "${VIEWER:-fixture}" ;;
  *"state all"*)
    echo call >>.git/queries
    if [ "$SLOW_GH" = 1 ]; then
      echo $$ >.git/helper-pid
      sleep 15 &
      echo $! >.git/child-pid
      wait
    fi
    test "$FAIL_GH" = 1 && exit 1
    if [ -f .git/prs ]; then cat .git/prs; exit; fi
    test "$DRAFT" = 1 || exit 0
    printf 'OPEN\told-tip\ttopic\t17\ttrue\tSynthetic change\tmain\tfixture\n' ;;
  *"state open"*) test "$DRAFT" = 1 || exit 0
    printf '17\tSynthetic change\ttopic\ttrue\n' ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(gh, fs::Permissions::from_mode(0o755)).unwrap();
    git(root, &["add", "scripts"]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["switch", "-qc", "topic"]);
    dir
}
fn compare(root: &Path, draft: bool) -> String {
    let run = |native| {
        let mut cmd = if native {
            Command::new(env!("CARGO_BIN_EXE_open-work"))
        } else {
            let mut cmd = Command::new("/bin/bash");
            // The historical parity fixtures deliberately use old commit dates.
            cmd.args(["scripts/open-work.sh", "--all"]);
            cmd
        };
        let out = cmd
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("DRAFT", if draft { "1" } else { "0" })
            .env("PATH", format!("{}/scripts:/usr/bin:/bin", root.display()))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        out
    };
    let old = run(false);
    assert_eq!(run(true), old);
    let out = String::from_utf8(old.stdout).unwrap();
    assert!(!out.trim().is_empty());
    assert!(
        out.lines().all(|line| ["- ", "->", "(", "none"]
            .iter()
            .any(|prefix| line.starts_with(prefix))),
        "{out}"
    );
    out
}
fn commit_file(root: &Path, file: &str, body: &str) {
    fs::write(root.join(file), body).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-qm", "update"]);
}
#[test]
fn local_changes_archives_and_unpushed_commits() {
    let dir = repo();
    let root = dir.path();
    assert!(compare(root, false).ends_with("none\n"));
    commit_file(root, "file with spaces", "local\n");
    assert!(compare(root, false).contains("never pushed"));
    git(root, &["tag", "archive/topic"]);
    assert!(compare(root, false).contains("retired: branch topic"));
    git(root, &["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    commit_file(root, "file with spaces", "local\nmore\n");
    fs::write(root.join("other"), "uncommitted text").unwrap();
    let out = compare(root, true);
    assert!(
        out.contains("1 unpushed commit(s)")
            && out.contains("PR #17 (topic, draft)")
            && out.contains("1 file(s)")
    );
    assert!(!out.contains("uncommitted text"));
}
#[test]
fn patch_matches_reverts_and_likely_landed_changes() {
    for file in ["sample", "file with spaces"] {
        let dir = repo();
        let root = dir.path();
        commit_file(root, file, "first\n");
        commit_file(root, file, "first\nsecond\n");
        git(root, &["switch", "-q", "main"]);
        commit_file(root, file, "first\nsecond\n");
        assert!(compare(root, false).ends_with("none\n"));
        git(root, &["rm", "-q", file]);
        git(root, &["commit", "-qm", "revert"]);
        assert!(compare(root, false).contains("branch topic"));
        commit_file(root, file, " first\nsecond \nextra\n");
        let report = compare(root, false);
        // Git appends a tab to the patch header of a path with spaces.
        // The script leaves that branch listed for review.
        if file == "sample" {
            assert!(report.contains("likely landed (100%"), "{report}");
        } else {
            assert!(report.contains("branch topic"), "{report}");
        }
    }
}

// Model fetched tips in the disposable repository's remote-tracking refs.
fn fetched(root: &Path, branch: &str, tip: &str) {
    git(
        root,
        &["update-ref", &format!("refs/remotes/origin/{branch}"), tip],
    );
}

fn history() -> tempfile::TempDir {
    let dir = repo();
    let root = dir.path();
    git(root, &["switch", "-q", "main"]);
    commit_file(root, "a.txt", "a\n");
    fetched(root, "main", "main");
    dir
}

fn branch(root: &Path, name: &str) {
    git(root, &["switch", "-qc", name, "main"]);
}

fn scan(root: &Path) -> Command {
    let mut cmd = Command::new("/bin/bash");
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", format!("{}/scripts:/usr/bin:/bin", root.display()))
        .arg("scripts/open-work.sh");
    cmd
}

fn output(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_blocked_process_probe_still_reports_and_releases_the_lock() {
    let dir = repo();
    let root = dir.path();
    let shim = root.join("scripts/ps");
    fs::write(&shim, "#!/bin/sh\nexit 127\n").unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
    let report = output(scan(root).env("DRAFT", "1"));
    assert!(
        report.contains("PR #17") && !report.contains("incomplete"),
        "{report}"
    );
    assert!(!root.join(".git/open-work/lock").is_symlink());
}

#[test]
fn a_reused_pid_does_not_hold_the_checkout_lock() {
    let dir = repo();
    let root = dir.path();
    let state = root.join(".git/open-work");
    fs::create_dir_all(&state).unwrap();
    let lock = state.join("lock");
    let pid = std::process::id();
    let start = Command::new("ps")
        .env("LC_ALL", "C")
        .env("TZ", "UTC0")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    assert!(start.status.success());
    let start = String::from_utf8(start.stdout)
        .unwrap()
        .replace(char::is_whitespace, "");
    assert!(!start.is_empty());
    // A live owner and a live legacy owner must both retain their lock.
    for owner in [format!("{pid}:{start}"), pid.to_string()] {
        std::os::unix::fs::symlink(&owner, &lock).unwrap();
        let report = output(scan(root).env("OPEN_WORK_SECONDS", "1"));
        assert!(report.contains("open-work incomplete"), "{report}");
        assert_eq!(fs::read_link(&lock).unwrap(), Path::new(&owner));
        fs::remove_file(&lock).unwrap();
    }
    for stale in [format!("{pid}:ThuJan100:00:001970"), "2147483647".into()] {
        std::os::unix::fs::symlink(stale, &lock).unwrap();
        let report = output(scan(root).env("OPEN_WORK_SECONDS", "5").env("DRAFT", "1"));
        assert!(
            report.contains("PR #17") && !report.contains("incomplete"),
            "{report}"
        );
        assert!(!lock.is_symlink());
    }
}

#[test]
fn failed_lookup_is_incomplete_and_retried() {
    let dir = repo();
    let root = dir.path();
    let report = output(scan(root).env("FAIL_GH", "1"));
    assert!(
        report.contains("open-work incomplete") && !report.contains("none"),
        "{report}"
    );
    assert!(output(scan(root).env("DRAFT", "1")).contains("PR #17"));
    assert_eq!(
        fs::read_to_string(root.join(".git/queries")).unwrap(),
        "call\ncall\n"
    );
}

#[test]
fn failed_fetch_is_incomplete_and_retried() {
    let dir = repo();
    let root = dir.path();
    git(root, &["remote", "add", "origin", "./missing-repository"]);
    let report = output(&mut scan(root));
    assert!(
        report.contains("open-work incomplete: could not fetch origin") && !report.contains("none"),
        "{report}"
    );
    git(root, &["remote", "remove", "origin"]);
    assert!(output(scan(root).env("DRAFT", "1")).contains("PR #17"));
}

#[test]
fn tag_on_main_does_not_hide_unpushed_topic() {
    let dir = repo();
    let root = dir.path();
    fetched(root, "topic", "main");
    commit_file(root, "pending", "new");
    git(root, &["tag", "topic", "main"]);
    let report = output(scan(root).arg("--all"));
    assert!(
        report.contains("branch topic: 1 unpushed commit(s)"),
        "{report}"
    );
}

#[test]
fn bulk_filter_keeps_new_work_on_a_reused_name_and_shares_one_scan() {
    use std::{io::Write, process::Stdio, time::Instant};
    let dir = history();
    let root = dir.path();
    branch(root, "old");
    commit_file(root, "old.txt", "old work");
    branch(root, "recent");
    let recent = |name: &str| {
        fs::write(root.join("new.txt"), name).unwrap();
        git(root, &["add", "new.txt"]);
        let out = Command::new("git")
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("PATH", "/usr/bin:/bin")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@localhost",
                "commit",
                "-qm",
                name,
                "--no-gpg-sign",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(git(root, &["rev-parse", "HEAD"]))
            .unwrap()
            .trim()
            .to_owned()
    };
    let closed = recent("closed");
    git(root, &["branch", "local-copy", &closed]);
    let other = recent("other");
    fetched(root, "other", &other);
    let merged = recent("merged");
    let tip = recent("new");
    fetched(root, "recent", &tip);
    fs::write(
        root.join(".git/prs"),
        format!(
            "CLOSED\t{closed}\tdone-0\t1\tfalse\tClosed\tmain\n\
         MERGED\t{merged}\trecent\t2\tfalse\tMerged\tmain\tpeer\n\
         OPEN\tother-tip\treview\t3\ttrue\tReview\tmain\tfixture\n\
         OPEN\tpeer-tip\tpeer-work\t5\tfalse\tPeer\tmain\tpeer\n\
         MERGED\t{other}\tother\t4\tfalse\tOther\tstaging\n"
        ),
    )
    .unwrap();
    let mut refs = Command::new("git")
        .current_dir(root)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = refs.stdin.take().unwrap();
    for i in 0..1200 {
        let oid = if i == 0 { &closed } else { &merged };
        writeln!(input, "create refs/remotes/origin/done-{i} {oid}").unwrap();
    }
    drop(input);
    assert!(refs.wait().unwrap().success());
    let shim = root.join("scripts/git");
    fs::write(
        &shim,
        "#!/bin/sh\necho \"$*\" >>.git/calls\nexec /usr/bin/git \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(shim, fs::Permissions::from_mode(0o755)).unwrap();
    let start = Instant::now();
    let first = scan(root).stdout(Stdio::piped()).spawn().unwrap();
    let report = output(&mut scan(root));
    assert_eq!(first.wait_with_output().unwrap().stdout, report.as_bytes());
    assert!(start.elapsed().as_secs() < 60);
    assert!(
        report.contains("branch recent:") && report.contains("PR #3 (review, draft)"),
        "{report}"
    );
    for name in ["local-copy", "done-0", "other"] {
        assert!(report.contains(&format!("branch {name}:")), "{report}");
    }
    assert!(!report.contains("branch old:") && !report.contains("branch done-1:"));
    assert!(!report.contains("PR #5"));
    assert_eq!(output(&mut scan(root)), report);
    assert_eq!(
        fs::read_to_string(root.join(".git/queries")).unwrap(),
        "call\n"
    );
    let all = output(scan(root).arg("--all"));
    assert!(
        all.contains("branch old:") && all.contains("branch recent:"),
        "{all}"
    );
    let calls = fs::read_to_string(root.join(".git/calls")).unwrap();
    assert!(
        !calls.contains("done-") && calls.lines().count() < 150,
        "{calls}"
    );
    git(root, &["tag", "archive/recent"]);
    assert!(output(&mut scan(root)).contains("retired: branch recent"));
    let peer = output(scan(root).env("VIEWER", "peer"));
    assert!(peer.contains("PR #5") && !peer.contains("PR #3"), "{peer}");
}

#[test]
fn stalled_git_preserves_finished_branches_and_counts_the_rest() {
    let dir = history();
    let root = dir.path();
    for name in ["first", "second", "third"] {
        branch(root, name);
        commit_file(root, name, name);
    }
    // Remove the unused topic from the synthetic history.
    git(root, &["branch", "-d", "topic"]);
    let shim = root.join("scripts/git");
    fs::write(&shim, "#!/bin/sh\ncase \"$*\" in 'rev-list '*..refs/heads/second) echo $$ >.git/stalled-pid; exec sleep 15 ;; esac\nexec /usr/bin/git \"$@\"\n").unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
    let start = std::time::Instant::now();
    let report = output(scan(root).arg("--all").env("OPEN_WORK_SECONDS", "2"));
    assert!(start.elapsed().as_secs() < 10);
    assert_stopped(root, "stalled-pid");
    assert!(
        report.contains("branch first:") && report.contains("2 branches not read"),
        "{report}"
    );
    fs::remove_file(shim).unwrap();
    assert!(output(scan(root).arg("--all")).contains("branch third:"));
}

fn assert_stopped(root: &Path, file: &str) {
    let pid = fs::read_to_string(root.join(".git").join(file)).unwrap();
    let state = Command::new("ps")
        .args(["-o", "stat=", "-p", pid.trim()])
        .output()
        .unwrap();
    assert!(
        state.stderr.is_empty() && (state.stdout.is_empty() || state.stdout.starts_with(b"Z")),
        "{state:?}"
    );
}

#[test]
fn deadline_stops_initial_git_and_slow_gh_with_its_child() {
    let dir = repo();
    let root = dir.path();
    let shim = root.join("scripts/git");
    fs::write(
        &shim,
        "#!/bin/sh\necho $$ >.git/initial-pid\nexec sleep 15\n",
    )
    .unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
    for slow in ["git", "gh"] {
        let start = std::time::Instant::now();
        let report = output(scan(root).env("OPEN_WORK_SECONDS", "2").env("SLOW_GH", "1"));
        assert!(start.elapsed().as_secs() < 10);
        assert!(
            report.contains("open-work incomplete") && !report.contains("none"),
            "{report}"
        );
        if slow == "git" {
            assert_stopped(root, "initial-pid");
            fs::remove_file(&shim).unwrap();
        } else {
            assert_stopped(root, "helper-pid");
            assert_stopped(root, "child-pid");
        }
    }
    assert!(output(scan(root).env("DRAFT", "1")).contains("PR #17"));
    assert_eq!(
        fs::read_to_string(root.join(".git/queries")).unwrap(),
        "call\ncall\n"
    );
}

#[test]
fn checkup_lists_unpushed_work_and_omits_landed_squashes() {
    assert!(include_str!("../../scripts/checkup.sh").contains("scripts/open-work.sh"));
    let dir = history();
    let root = dir.path();
    branch(root, "feat/x");
    commit_file(root, "b.txt", "b\n");
    git(root, &["switch", "-q", "main"]);
    assert!(compare(root, false).contains("feat/x"));
    for name in ["merged", "open"] {
        let topic = format!("feat/{name}");
        branch(root, &topic);
        let file = format!("{name}.txt");
        commit_file(root, &file, &format!("{name}\n"));
        commit_file(root, &file, &format!("{name}\nmore\n"));
        fetched(root, &topic, "HEAD");
    }
    git(root, &["switch", "-q", "main"]);
    git(root, &["merge", "-q", "--squash", "feat/merged"]);
    git(root, &["commit", "-qm", "squash"]);
    commit_file(root, "merged.txt", "Merged\nmore\n");
    git(root, &["switch", "-qc", "feat/reverted", "main~2"]);
    commit_file(root, "r.txt", "r\n");
    git(root, &["switch", "-q", "main"]);
    git(root, &["merge", "-q", "--squash", "feat/reverted"]);
    git(root, &["commit", "-qm", "squash"]);
    git(root, &["revert", "--no-edit", "HEAD"]);
    fetched(root, "main", "main");
    git(root, &["branch", "feat/local-only", "feat/merged"]);
    let out = compare(root, false);
    assert!(
        out.contains("feat/open") && out.contains("feat/reverted"),
        "{out}"
    );
    assert!(
        !out.contains("merged") && !out.contains("local-only"),
        "{out}"
    );
}

fn lines(key: &str) -> String {
    (0..10).map(|i| format!("{key} line {i}\n")).collect()
}

#[test]
fn split_work_counts_new_lines_and_keeps_unpushed_changes_visible() {
    let dir = history();
    let root = dir.path();
    branch(root, "fix/split");
    commit_file(root, "x.txt", &lines("x"));
    commit_file(root, "y.txt", &lines("y"));
    git(root, &["switch", "-q", "main"]);
    // A squash has a distinct message even when both commits have the
    // same tree, parent and timestamp. Keep the fork before both files.
    fs::write(root.join("x.txt"), lines("x")).unwrap();
    git(root, &["add", "x.txt"]);
    git(root, &["commit", "-qm", "land x separately"]);
    commit_file(
        root,
        "y.txt",
        &lines("y").replace("y line 9", "y line nine"),
    );
    branch(root, "feat/pushed");
    commit_file(root, "z.txt", &lines("z"));
    fetched(root, "feat/pushed", "HEAD");
    commit_file(root, "w.txt", "new work\n");
    git(root, &["switch", "-q", "main"]);
    commit_file(root, "z.txt", &format!("{}z footer\n", lines("z")));
    fetched(root, "main", "main");
    branch(root, "refactor/move");
    let moved: String = (0..10).rev().map(|i| format!("  x line {i}\n")).collect();
    commit_file(root, "x.txt", &moved);
    branch(root, "fix/odd-name");
    commit_file(root, "q$(touch${IFS}PWNED)'.txt", "odd\n");
    branch(root, "chore/rm");
    git(root, &["rm", "-q", "a.txt"]);
    git(root, &["commit", "-qm", "remove"]);
    branch(root, "scratch");
    commit_file(root, "s.txt", "scratch only\n");
    git(root, &["switch", "-q", "main"]);
    assert_eq!(
        git(root, &["merge-base", "main", "fix/split"]),
        git(root, &["rev-parse", "fix/split~2"])
    );
    let out = compare(root, false);
    assert!(out.contains("- branch fix/split: likely landed (95% of its added lines are on main): look, then delete the branch"),"{out}");
    for name in ["scratch", "chore/rm", "refactor/move", "fix/odd-name"] {
        assert!(
            out.contains(&format!(
                "- branch {name}: 1 commit(s) not in main, never pushed"
            )),
            "{out}"
        );
    }
    assert!(
        out.contains("- branch feat/pushed: 1 unpushed commit(s)")
            && !out.contains("feat/pushed: likely landed"),
        "{out}"
    );
    assert!(!out.contains('?'));
    assert_no_sentinel(root);
}

fn assert_no_sentinel(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        assert_ne!(entry.file_name(), "PWNED");
        if entry.file_type().unwrap().is_dir() {
            assert_no_sentinel(&entry.path());
        }
    }
}

#[test]
fn archives_cover_local_and_remote_tips_until_the_next_commit() {
    let dir = history();
    let root = dir.path();
    branch(root, "fix/reworded");
    commit_file(root, "f.txt", &lines("fix"));
    git(root, &["switch", "-q", "--detach", "main"]);
    commit_file(root, "r.txt", "remote\n");
    fetched(root, "feat/remote", "HEAD");
    git(root, &["switch", "-q", "main"]);
    commit_file(
        root,
        "f.txt",
        &lines("Fix").replace("line ", "line number "),
    );
    fetched(root, "main", "main");
    let out = compare(root, false);
    assert!(out.contains("- branch fix/reworded: 1 commit(s) not in main, never pushed (if its work landed elsewhere, retire it: git tag archive/fix/reworded fix/reworded)"),"{out}");
    git(root, &["tag", "archive/fix/reworded", "fix/reworded"]);
    git(root, &["tag", "archive/feat/remote", "origin/feat/remote"]);
    let out = compare(root, false);
    for name in ["fix/reworded", "feat/remote"] {
        assert!(!out.contains(&format!("- branch {name}")), "{out}");
        assert!(
            out.contains(&format!(
                "(retired: branch {name} matches tag archive/{name}; a new commit lists it again)"
            )),
            "{out}"
        );
    }
    assert!(out.trim_end().ends_with("none"));
    git(root, &["switch", "-q", "fix/reworded"]);
    commit_file(root, "g.txt", "new work after retiring\n");
    git(root, &["switch", "-q", "main"]);
    let out = compare(root, false);
    assert!(
        out.contains("- branch fix/reworded: 2 commit(s) not in main, never pushed")
            && !out.contains("retired: branch fix/reworded"),
        "{out}"
    );
}
