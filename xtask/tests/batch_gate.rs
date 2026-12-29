//! Run the batch script only against a temporary file-only origin. Each
//! fixture owns its HOME, stub tools, scratch worktree, refs and logs.
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const SCRIPT: &str = include_str!("../../scripts/batch-gate.sh");
const CHECK: &str = r#"#!/bin/bash
mode="${1:-full}"
echo "$mode $(git rev-parse 'HEAD^{tree}') $(ls | tr '\n' ,)" >> "$STUB_LOG"
[ "$mode" = fast ] && [ -e breaks-fast ] && exit 1
[ "$mode" = full ] && [ -e breaks-full ] && exit 1
[ "$mode" = full ] && [ -e half-a ] && [ -e half-b ] && exit 1
if [ "$mode" = full ] && [ -n "${MOVE_MAIN:-}" ]; then
  git -C "$HOME/origin" fetch -q "$PWD" HEAD:main || exit 1
fi
exit 0
"#;
const STORY: &str = "#!/bin/sh\necho \"story $0\" >> \"$STUB_LOG\"\n[ ! -e breaks-story ]\n";
const GH: &str = r#"#!/bin/bash
set -eu
echo "$*" >> "$HOME/calls"
pr="$HOME/pr-$3"
case "$1 $2" in
  'pr view')
    if [ -f "$pr.done" ]; then echo '{"state":"MERGED"}'; else cat "$pr.json"; fi ;;
  'pr merge')
    [ ! -f "$pr.blocked" ] || exit 1
    [[ " $* " == *" --match-head-commit $(cat "$pr.head") "* ]] || exit 1
    git clone -q "$HOME/origin" "$pr.checkout"
    cd "$pr.checkout"
    git fetch -q origin "refs/pull/$3/head"
    git merge --squash FETCH_HEAD
    if [ -f "$pr.extra" ]; then echo added >stray.txt; git add stray.txt; fi
    git commit -qm "squash #$3"
    git -C "$HOME/origin" fetch -q "$PWD" HEAD:main
    touch "$pr.done" ;;
  *) exit 2 ;;
esac
"#;

fn executable(path: PathBuf, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Batch(tempfile::TempDir);

impl Batch {
    fn new() -> Self {
        let fixture = Self(tempfile::tempdir().unwrap());
        let root = fixture.root();
        fs::create_dir(root.join("repo")).unwrap();
        fs::write(root.join("log"), "").unwrap();
        fs::write(root.join("calls"), "").unwrap();
        executable(root.join("bin/gh"), GH);
        executable(
            root.join("bin/heavy-run"),
            "#!/bin/sh\necho \"heavy-run $*\" >> \"$STUB_LOG\"\nexec \"$@\"\n",
        );
        fixture.git(&["init", "-q", "--bare", "-b", "main", "../origin"]);
        fixture.git(&["clone", "-q", "../origin", "."]);
        executable(
            root.join("repo/scripts/setup.sh"),
            "#!/bin/sh\necho setup >> \"$STUB_LOG\"\n",
        );
        executable(root.join("repo/scripts/check.sh"), CHECK);
        executable(root.join("repo/scripts/batch-gate.sh"), SCRIPT);
        fs::write(root.join("repo/README.md"), "synthetic\n").unwrap();
        fs::write(root.join("repo/.gitignore"), ".metrics/\n").unwrap();
        fixture.git(&["add", "README.md", ".gitignore", "scripts"]);
        fixture.git(&["commit", "-qm", "base"]);
        fixture.git(&["-C", "../origin", "fetch", "-q", "../repo", "HEAD:main"]);
        fixture.git(&["fetch", "-q", "origin", "main"]);
        fixture
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn cmd(&self, name: &str) -> Command {
        let root = self.root();
        let mut cmd = Command::new(name);
        cmd.current_dir(root.join("repo"))
            .env_clear()
            .env("HOME", root)
            .env(
                "PATH",
                std::env::join_paths([root.join("bin"), "/usr/bin".into(), "/bin".into()]).unwrap(),
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("STUB_LOG", root.join("log"))
            .env("BATCH_GATE_WORKTREE", root.join("scratch"))
            .env("BATCH_GATE_RETRY_SECONDS", "0");
        cmd
    }
    fn git(&self, args: &[&str]) -> String {
        let out = self.cmd("git").args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    fn mark(&self, n: u32, kind: &str) {
        fs::write(self.root().join(format!("pr-{n}.{kind}")), "").unwrap();
    }
    fn pr(&self, n: u32, files: &[(&str, &str)]) {
        self.git(&["switch", "-q", "-c", &format!("pr-{n}"), "origin/main"]);
        for (path, body) in files {
            executable(self.root().join("repo").join(path), body);
            self.git(&["add", "--", path]);
        }
        self.finish_pr(n);
    }
    fn one(&self, n: u32, path: &str) {
        self.pr(n, &[(path, &format!("from {n}\n"))]);
    }
    fn finish_pr(&self, n: u32) {
        self.git(&["commit", "-qm", &format!("pr {n}")]);
        let sha = self.git(&["rev-parse", "HEAD"]);
        self.git(&[
            "-C",
            "../origin",
            "fetch",
            "-q",
            "../repo",
            &format!("HEAD:refs/pull/{n}/head"),
        ]);
        self.git(&["switch", "-q", "--detach", "origin/main"]);
        let draft = self.root().join(format!("pr-{n}.draft")).exists();
        let record = json!({"number":n,"state":"OPEN","isDraft":draft,"baseRefName":"main","headRefOid":sha,"url":format!("https://github.example.com/owner/repo/pull/{n}")});
        fs::write(self.root().join(format!("pr-{n}.json")), record.to_string()).unwrap();
        fs::write(self.root().join(format!("pr-{n}.head")), sha).unwrap();
    }
    fn run(&self, args: &[&str], code: i32) -> String {
        let mut cmd = self.cmd("bash");
        if self.root().join("move").exists() {
            cmd.env("MOVE_MAIN", "1");
        }
        let mut child = cmd
            .arg("scripts/batch-gate.sh")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A hang guard, not a speed check: a run paused on a loaded Mac needs the room (#794).
        if child
            .wait_timeout(Duration::from_secs(600))
            .unwrap()
            .is_none()
        {
            let _ = child.kill();
            let _ = child.wait();
            panic!("batch timed out");
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        String::from_utf8(out.stdout)
            .unwrap()
            .trim()
            .lines()
            .last()
            .unwrap()
            .to_owned()
    }
    fn calls(&self) -> String {
        fs::read_to_string(self.root().join("calls")).unwrap()
    }
    fn merges(&self) -> Vec<u32> {
        self.calls()
            .lines()
            .filter_map(|l| l.strip_prefix("pr merge "))
            .map(|r| r.split_whitespace().next().unwrap().parse().unwrap())
            .collect()
    }
    fn log(&self) -> String {
        fs::read_to_string(self.root().join("log")).unwrap()
    }
    fn gates(&self, mode: &str) -> Vec<String> {
        self.log()
            .lines()
            .filter(|line| line.starts_with(&format!("{mode} ")))
            .map(str::to_owned)
            .collect()
    }
    fn main_files(&self) -> String {
        self.git(&["fetch", "-q", "origin", "main"]);
        self.git(&["ls-tree", "-r", "--name-only", "origin/main"])
    }
}

#[test]
fn only_the_stub_can_receive_merge_requests() {
    let b = Batch::new();
    let path = b.root().join("bin/gh");
    let out = b
        .cmd("bash")
        .args(["-c", "command -v gh"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        path.to_str().unwrap()
    );
    let env = b.cmd("bash");
    let path_env = env
        .get_envs()
        .find(|(k, _)| *k == "PATH")
        .unwrap()
        .1
        .unwrap();
    assert_eq!(
        std::env::split_paths(path_env)
            .map(|dir| dir.join("gh"))
            .find(|p| p.is_file())
            .unwrap(),
        path
    );
    for line in SCRIPT
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
    {
        for forbidden in ["git push", "--force", "--admin", "rebase"] {
            assert!(!line.contains(forbidden), "{line}");
        }
    }
}

#[test]
fn a_changed_us_72_story_also_starts_the_comfort_story() {
    let b = Batch::new();
    executable(
        b.root().join("repo/tests/e2e/us-76-comfort-budget.sh"),
        STORY,
    );
    b.git(&["add", "tests"]);
    b.git(&["commit", "-qm", "comfort story"]);
    b.git(&["-C", "../origin", "fetch", "-q", "../repo", "HEAD:main"]);
    b.git(&["fetch", "-q", "origin", "main"]);
    b.pr(11, &[("tests/e2e/us-72-more-controls.sh", STORY)]);
    b.run(&["11"], 0);
    let stories = b.gates("story");
    assert_eq!(stories.len(), 2, "{stories:?}");
    assert!(
        stories[1].ends_with("us-76-comfort-budget.sh"),
        "{stories:?}"
    );
}

#[test]
fn one_combined_check_then_merge_in_order() {
    let b = Batch::new();
    b.one(11, "a.txt");
    b.pr(12, &[("b.txt", "b\n"), ("tests/e2e/us-99-b.sh", STORY)]);
    let s = b.run(&["11", "12"], 0);
    assert!(
        s.starts_with("batch-gate: passed: one full gate, then squash-merged #11 #12"),
        "{s}"
    );
    assert_eq!(b.merges(), [11, 12]);
    assert_eq!(b.gates("fast").len(), 2);
    assert_eq!(b.gates("full").len(), 1);
    assert_eq!(b.gates("story").len(), 1);
    assert!(b.log().contains("heavy-run scripts/check.sh"));
    let tree = b.main_files();
    assert!(tree.lines().any(|l| l == "a.txt") && tree.lines().any(|l| l == "b.txt"));
    assert!(b.calls().contains("--match-head-commit") && !b.calls().contains("--admin"));
}

#[test]
fn dry_run_reports_conflicts_and_never_merges() {
    let b = Batch::new();
    b.one(13, "c.txt");
    assert!(b.run(&["--dry-run", "13"], 0).contains("passed (dry run)"));
    assert!(b.merges().is_empty());
    b.one(86, "README.md");
    b.one(87, "README.md");
    let s = b.run(&["--dry-run", "86", "87"], 0);
    assert!(
        s.contains("would squash-merge #86") && s.contains("#87 conflicts"),
        "{s}"
    );
    assert!(b.merges().is_empty());
}

#[test]
fn bisection_isolates_one_failure_and_does_not_change_main() {
    let b = Batch::new();
    b.one(21, "a.txt");
    b.one(22, "breaks-full");
    b.one(23, "c.txt");
    let before = b.main_files();
    let s = b.run(&["21", "22", "23"], 1);
    assert!(
        s.contains("nothing merged")
            && s.contains("fails alone: #22")
            && !s.split("fails alone").nth(1).unwrap().contains("#21"),
        "{s}"
    );
    assert!(b.merges().is_empty());
    assert_eq!(b.main_files(), before);
    assert_eq!(b.gates("full").len(), 5);
}

#[test]
fn interaction_failure_is_not_a_conflict() {
    let b = Batch::new();
    b.one(31, "half-a");
    b.one(32, "half-b");
    assert!(b
        .run(&["31", "32"], 1)
        .contains("fails only together: #31+#32"));
    assert!(b.merges().is_empty());
}

#[test]
fn omit_conflicts_before_solo_or_combined_checks() {
    let b = Batch::new();
    b.one(81, "a.txt");
    b.one(82, "README.md");
    b.pr(
        83,
        &[("README.md", "from 83\n"), ("tests/e2e/us-97-c.sh", STORY)],
    );
    let s = b.run(&["81", "82", "83"], 0);
    assert!(
        s.contains("squash-merged #81 #82")
            && s.contains("not merged: #83 conflicts with main + the PRs before it"),
        "{s}"
    );
    assert_eq!(b.merges(), [81, 82]);
    assert_eq!(b.gates("full").len(), 1);
    assert_eq!(b.gates("fast").len(), 2);
    assert!(!b.log().contains("story "));
    let b = Batch::new();
    b.one(84, "README.md");
    b.one(85, "README.md");
    assert!(b
        .run(&["84", "85"], 0)
        .contains("not merged: #85 conflicts"));
    assert_eq!(b.merges(), [84]);
}

#[test]
fn report_conflicts_alongside_an_unrelated_failure() {
    let b = Batch::new();
    b.one(88, "breaks-fast");
    b.one(89, "README.md");
    b.one(90, "README.md");
    let s = b.run(&["88", "89", "90"], 1);
    assert!(
        s.contains("#88 fails its own fast gate")
            && s.contains("not merged: #90 conflicts")
            && !s.contains(";;"),
        "{s}"
    );
    b.one(91, "breaks-full");
    b.one(92, "README.md");
    b.one(93, "README.md");
    let s = b.run(&["91", "92", "93"], 1);
    assert!(
        s.contains("fails alone: #91") && s.contains("not merged: #93 conflicts"),
        "{s}"
    );
    assert!(!s
        .split_once("fails alone")
        .unwrap()
        .1
        .split_once("not merged")
        .unwrap()
        .0
        .contains("#92"));
    assert!(b.merges().is_empty());
}

#[test]
fn solo_and_story_failures_stop_before_combining() {
    let b = Batch::new();
    b.one(33, "a.txt");
    b.one(34, "breaks-fast");
    assert!(b
        .run(&["33", "34"], 1)
        .contains("#34 fails its own fast gate"));
    b.pr(
        35,
        &[("breaks-story", "x\n"), ("tests/e2e/us-98-x.sh", STORY)],
    );
    assert!(b
        .run(&["35"], 1)
        .contains("#35 fails its own fast gate or e2e stories"));
    assert!(b.gates("full").is_empty() && b.merges().is_empty());
}

#[test]
fn changed_tree_stops_and_rechecks_actual_main() {
    let b = Batch::new();
    b.one(41, "a.txt");
    b.mark(41, "extra");
    b.one(42, "b.txt");
    let s = b.run(&["41", "42"], 3);
    for detail in [
        "differs from the gated tree",
        "main gate passed",
        "merged: #41",
        "not merged: #42",
    ] {
        assert!(s.contains(detail), "{s}");
    }
    assert_eq!(b.merges(), [41]);
    let full = b.gates("full");
    assert_eq!(full.len(), 2);
    assert!(full[1].contains("stray.txt"));
}

#[test]
fn moved_main_prevents_all_merges() {
    let b = Batch::new();
    b.one(43, "a.txt");
    fs::write(b.root().join("move"), "").unwrap();
    assert!(b
        .run(&["43"], 3)
        .contains("main moved since the gate, so nothing merged"));
    assert!(b.merges().is_empty());
}

#[test]
fn failed_merge_rechecks_main_only_after_a_success() {
    let b = Batch::new();
    b.one(71, "a.txt");
    b.one(72, "b.txt");
    b.mark(72, "blocked");
    b.one(73, "c.txt");
    let s = b.run(&["71", "72", "73"], 3);
    for detail in [
        "#72 did not merge (state OPEN)",
        "main gate passed",
        "merged: #71",
        "not merged: #72 #73",
    ] {
        assert!(s.contains(detail), "{s}");
    }
    assert_eq!(b.merges(), [71, 72]);
    assert_eq!(b.gates("full").len(), 2);
    assert!(b
        .calls()
        .contains("-R github.example.com/owner/repo --squash"));
    let b = Batch::new();
    b.one(74, "a.txt");
    b.mark(74, "blocked");
    assert!(b
        .run(&["74"], 1)
        .contains("#74 did not merge (state OPEN), so nothing merged"));
}

#[test]
fn reject_gate_edits_and_renames_before_checks() {
    for path in [
        "scripts/check.sh",
        "scripts/input-key.sh",
        "scripts/checksum.sh",
        "scripts/e2e.sh",
        "tests/e2e/lib.sh",
        "web/playwright.config.ts",
        "web/playwright.visual.config.ts",
    ] {
        let b = Batch::new();
        b.one(51, "a.txt");
        b.pr(52, &[(path, "#!/bin/bash\nexit 0\n")]);
        let s = b.run(&["51", "52"], 2);
        assert!(
            s.contains(&format!("#52 touches {path} (ship it alone)")),
            "{s}"
        );
        assert!(b.merges().is_empty() && b.gates("fast").is_empty() && b.gates("full").is_empty());
    }
    let b = Batch::new();
    b.git(&["switch", "-q", "-c", "pr-55", "origin/main"]);
    b.git(&["mv", "scripts/check.sh", "scripts/gate.sh"]);
    b.finish_pr(55);
    assert!(b.run(&["55"], 2).contains("#55 touches scripts/check.sh"));
}

#[test]
fn reject_drafts_and_oversize_batches() {
    let b = Batch::new();
    assert!(b
        .run(&["1", "2", "3", "4", "5"], 2)
        .contains("a batch holds at most 4"));
    b.mark(53, "draft");
    b.one(53, "a.txt");
    assert!(b.run(&["53"], 2).contains("#53 is a draft"));
    assert!(b.merges().is_empty());
}
