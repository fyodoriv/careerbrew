//! Each test owns a local origin, checkout, HOME, command log and fake GitHub API.
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

struct Repo(tempfile::TempDir);

impl Repo {
    fn new() -> Self {
        let repo = Self(tempfile::tempdir().unwrap());
        let root = repo.root();
        fs::create_dir(root.join("bin")).unwrap();
        let gh = root.join("bin/gh");
        fs::write(
            &gh,
            r#"#!/bin/sh
set -eu
echo "$*" >> "$HOME/calls"
case "$*" in
  *ci.yml/runs*) cat "$HOME/ci" ;;
  *protection*) cat "$HOME/protection" ;;
  *actions/runs*) cat "$HOME/runs" ;;
  *check-runs*) cat "$HOME/checks" ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(gh, fs::Permissions::from_mode(0o755)).unwrap();
        repo.git(&["init", "--bare", "-q", "-b", "main", "origin"]);
        repo.git(&["clone", "-q", "origin", "checkout"]);
        fs::create_dir_all(root.join("checkout/crates/vault")).unwrap();
        fs::write(
            root.join("checkout/Cargo.toml"),
            "[workspace.metadata.careerbrew]\nname = \"careerbrew\"\n",
        )
        .unwrap();
        fs::write(
            root.join("checkout/crates/vault/Cargo.toml"),
            "[package]\nname = \"careerbrew\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        repo.git(&["-C", "checkout", "add", "Cargo.toml", "crates"]);
        repo
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn command(&self, name: &str) -> Command {
        let mut cmd = Command::new(name);
        cmd.env_clear()
            .current_dir(self.root())
            .env("HOME", self.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env(
                "PATH",
                format!("{}/bin:/usr/bin:/bin", self.root().display()),
            );
        cmd
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self.command("git").args(args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    fn commit(&self, subject: &str) -> String {
        self.git(&[
            "-C",
            "checkout",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            subject,
            "-m",
            "BODY_ONLY",
        ]);
        self.git(&[
            "-C",
            "origin",
            "fetch",
            "-q",
            "../checkout",
            "main:main",
            "--tags",
        ]);
        self.git(&["-C", "checkout", "rev-parse", "HEAD"])
    }

    fn invoke(&self, cmd: Command, args: &[&str]) -> (String, String, String) {
        let (status, outputs, stdout, calls) = self.finish(cmd, args);
        assert!(status.success(), "{stdout}");
        (outputs, stdout, calls)
    }

    fn finish(&self, mut cmd: Command, args: &[&str]) -> (ExitStatus, String, String, String) {
        let root = self.root();
        fs::write(root.join("out"), "prior=kept\n").unwrap();
        fs::write(root.join("calls"), "").unwrap();
        let mut child = cmd
            .args(args)
            .args([
                "--repo",
                "example/careerbrew",
                "--repo-dir",
                "checkout",
                "--github-output",
                "out",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(Duration::from_secs(30))
            .unwrap()
            .is_none()
        {
            let _ = child.kill();
            let _ = child.wait();
            panic!("release driver timed out");
        }
        let out = child.wait_with_output().unwrap();
        let outputs = fs::read_to_string(root.join("out")).unwrap();
        (
            out.status,
            outputs.strip_prefix("prior=kept\n").unwrap().into(),
            String::from_utf8(out.stdout).unwrap(),
            fs::read_to_string(root.join("calls")).unwrap(),
        )
    }

    fn run(&self, args: &[&str]) -> (String, String, String) {
        self.invoke(self.command(env!("CARGO_BIN_EXE_release-checks")), args)
    }

    fn green(&self) {
        fs::write(self.root().join("protection"),json!({"required_status_checks":{"checks":[{"context":"local-gate"},{"context":"public-readiness"}]}}).to_string()).unwrap();
        fs::write(self.root().join("ci"),json!({"workflow_runs":[{"id":5,"status":"completed","conclusion":"success"},{"id":2,"status":"completed","conclusion":"failure"}]}).to_string()).unwrap();
        let mut checks = String::new();
        for (id, name, conclusion) in [
            (1, "local-gate", "success"),
            (3, "public-readiness", "success"),
            (4, "e2e-1 (ubuntu-24.04) / part", "skipped"),
            (5, "checks (ubuntu-24.04) / part", "success"),
        ] {
            checks.push_str(&format!(
                "{}\n",
                json!({"id":id,"name":name,"status":"completed","conclusion":conclusion})
            ));
        }
        fs::write(self.root().join("checks"), checks).unwrap();
        self.unfinished_runs(&[]);
    }

    /// The unfinished push runs of the head of main: a workflow file and its check suite.
    fn unfinished_runs(&self, runs: &[(&str, u64)]) {
        let runs: Vec<_> = runs
            .iter()
            .map(|(file, suite)| json!({"path":format!(".github/workflows/{file}"),"event":"push","head_branch":"main","status":"in_progress","check_suite_id":suite}))
            .collect();
        fs::write(
            self.root().join("runs"),
            json!({"workflow_runs":runs}).to_string(),
        )
        .unwrap();
    }

    fn gate(&self, sha: &str, conclusion: &str) -> (String, String, String) {
        let (status, outputs, stdout, calls) = self.gate_status(sha, conclusion);
        assert!(status.success(), "{stdout}");
        (outputs, stdout, calls)
    }

    fn summary(&self) -> String {
        fs::read_to_string(self.root().join("summary")).unwrap_or_default()
    }

    fn gate_status(&self, sha: &str, conclusion: &str) -> (ExitStatus, String, String, String) {
        let _ = fs::remove_file(self.root().join("summary"));
        let event = json!({"workflow_run":{"event":"push","head_branch":"main","head_sha":sha,"conclusion":conclusion}});
        fs::write(self.root().join("event"), event.to_string()).unwrap();
        let mut cmd = self.command(env!("CARGO_BIN_EXE_release-checks"));
        cmd.env("GITHUB_STEP_SUMMARY", self.root().join("summary"));
        let args = [
            "gate",
            "--event",
            "workflow_run",
            "--event-json",
            "event",
            "--wait-seconds",
            "0",
        ];
        self.finish(cmd, &args)
    }
}

#[test]
fn release_once_then_ignore_docs_and_a_stale_tip() {
    let repo = Repo::new();
    repo.commit("feat: first feature");
    let sha = repo.commit("docs: readme");
    let plan = |tip: &str| repo.run(&["plan", "--sha", tip, "--notes", "outdir/notes.md"]);
    let (out, _, _) = plan("origin/main");
    assert_eq!(out,format!("needed=true\nversion=0.1.0\ntag=v0.1.0\nbump=pyproject\nnotes=outdir/notes.md\nsha={sha}\n"));
    let notes = fs::read_to_string(repo.root().join("outdir/notes.md")).unwrap();
    assert!(notes.contains("- feat: first feature") && !notes.contains("BODY_ONLY"));
    repo.git(&[
        "-C",
        "checkout",
        "tag",
        "-a",
        "v0.1.0",
        "-m",
        "careerbrew 0.1.0",
    ]);
    repo.commit("docs: only docs since the tag");
    let (out, notice, _) = plan("origin/main");
    assert_eq!(out, "needed=false\n");
    assert!(notice.contains("::notice::") && notice.contains("nothing to release"));
    let (out, notice, _) = plan(&sha);
    assert_eq!(out, "needed=false\n");
    assert!(notice.contains("no longer the head"));
    repo.commit("fix: repair");
    assert!(plan("origin/main").0.contains("tag=v0.1.1\nbump=patch"));
}

#[test]
fn require_green_ci_and_complete_checks_for_current_tip() {
    let repo = Repo::new();
    let sha = repo.commit("fix: something");
    repo.green();
    let (out, _, calls) = repo.gate(&sha, "success");
    assert_eq!(out, format!("release=true\nsha={sha}\n"));
    assert!(calls.contains("--paginate") && calls.contains(&format!("head_sha={sha}")));
    fs::write(
        repo.root().join("ci"),
        r#"{"workflow_runs":[{"id":5,"status":"completed","conclusion":"failure"}]}"#,
    )
    .unwrap();
    let (out, notice, _) = repo.gate(&sha, "success");
    assert_eq!(out, "release=false\n");
    assert!(notice.contains("::notice::"));
    repo.green();
    let path = repo.root().join("checks");
    let checks = fs::read_to_string(&path).unwrap();
    // public-readiness still runs: its end starts the gate again, so this run stays green.
    let add = |check: serde_json::Value| fs::write(&path, format!("{checks}{check}\n")).unwrap();
    add(
        json!({"id":3,"name":"public-readiness","status":"in_progress","conclusion":null,"check_suite":{"id":7}}),
    );
    repo.unfinished_runs(&[("public-readiness.yml", 7)]);
    let (out, _, _) = repo.gate(&sha, "success");
    assert_eq!(out, "release=false\n");
    assert_eq!(
        repo.summary(),
        "No release: still waiting: required check 'public-readiness' is in_progress.\n"
    );
    // Nobody reports the end of another check, so this run ends red.
    add(
        json!({"id":9,"name":"nightly","status":"queued","conclusion":null,"check_suite":{"id":9}}),
    );
    for runs in [&[][..], &[("public-readiness.yml", 7)][..]] {
        repo.unfinished_runs(runs);
        let (status, out, _, _) = repo.gate_status(&sha, "success");
        assert_eq!((status.code(), out.as_str()), (Some(1), "release=false\n"));
        assert_eq!(
            repo.summary(),
            "No release: the wait time is over: check 'nightly' is queued.\n"
        );
    }
    // CI is not done yet: its end starts the gate again, so this run stays green.
    fs::write(repo.root().join("ci"), r#"{"workflow_runs":[]}"#).unwrap();
    let (out, _, _) = repo.gate(&sha, "success");
    assert_eq!(out, "release=false\n");
    assert!(repo.summary().starts_with("No release: still waiting: "));
    repo.green();
    fs::write(&path, "invalid").unwrap();
    let (out, notice, _) = repo.gate(&sha, "success");
    assert_eq!(out, "release=false\n");
    assert!(notice.contains("could not verify checks"));
}

#[test]
fn only_checks_of_a_push_to_main_and_of_other_services_count() {
    let repo = Repo::new();
    let sha = repo.commit("fix: something");
    repo.green();
    let path = repo.root().join("checks");
    let checks = fs::read_to_string(&path).unwrap();
    let check = |id: u64, name: &str, conclusion: &str, suite: u64| json!({"id":id,"name":name,"status":"completed","conclusion":conclusion,"check_suite":{"id":suite}});
    let add = |rows: &[serde_json::Value]| {
        let rows: String = rows.iter().map(|row| format!("{row}\n")).collect();
        fs::write(&path, format!("{checks}{rows}")).unwrap();
    };
    let run = |branch: &str, suite: u64| json!({"path":".github/workflows/ci.yml","event":"push","head_branch":branch,"status":"completed","check_suite_id":suite});
    // Two pages of runs, as `gh api --paginate` prints them.
    let pages = format!(
        "{}{}",
        json!({"workflow_runs":[run("main", 20)]}),
        json!({"workflow_runs":[run("probe", 21), run("other", 22)]})
    );
    fs::write(repo.root().join("runs"), pages).unwrap();
    add(&[
        check(30, "e2e-2 (ubuntu-24.04) / part", "cancelled", 21),
        check(31, "probe-only", "success", 22),
    ]);
    let (out, _, _) = repo.gate(&sha, "success");
    assert_eq!(out, format!("release=true\nsha={sha}\n"));
    // A later green run of another branch does not hide the red check of main.
    for conclusion in ["failure", "cancelled"] {
        add(&[
            check(30, "suite", conclusion, 20),
            check(31, "suite", "success", 22),
        ]);
        let (out, _, _) = repo.gate(&sha, "success");
        assert_eq!(out, "release=false\n");
        assert_eq!(
            repo.summary(),
            format!("No release: check 'suite' concluded {conclusion}.\n")
        );
    }
    // No workflow run has the suite of a check from another service.
    add(&[check(30, "scanner", "failure", 99)]);
    assert_eq!(repo.gate(&sha, "success").0, "release=false\n");
    add(&[]);
    fs::write(repo.root().join("runs"), "invalid").unwrap();
    let (out, notice, _) = repo.gate(&sha, "success");
    assert_eq!(out, "release=false\n");
    assert!(notice.contains("could not verify checks"));
}

#[test]
fn reject_unsuccessful_or_outdated_trigger_before_api_calls() {
    let repo = Repo::new();
    let sha = repo.commit("fix: something");
    for conclusion in ["failure", "cancelled", "skipped"] {
        let (out, notice, calls) = repo.gate(&sha, conclusion);
        assert_eq!(out, "release=false\n");
        assert!(notice.contains("::notice::") && calls.is_empty());
    }
    let (out, notice, calls) = repo.gate(&"b".repeat(40), "success");
    assert_eq!(out, "release=false\n");
    assert!(notice.contains("not the head of main") && calls.is_empty());
}

#[test]
fn dispatch_honors_protected_contexts_and_falls_back_when_unavailable() {
    let repo = Repo::new();
    let sha = repo.commit("fix: something");
    repo.green();
    let protection = repo.root().join("protection");
    let dispatch = || {
        repo.run(&[
            "gate",
            "--event",
            "workflow_dispatch",
            "--wait-seconds",
            "0",
        ])
    };
    fs::write(
        &protection,
        r#"{"required_status_checks":{"contexts":["extra"]}}"#,
    )
    .unwrap();
    // No run of the gate comes for a required check that nobody reports, so this one ends red.
    let (status, outputs, _, _) = repo.finish(
        repo.command(env!("CARGO_BIN_EXE_release-checks")),
        &[
            "gate",
            "--event",
            "workflow_dispatch",
            "--wait-seconds",
            "0",
        ],
    );
    assert_eq!(
        (status.code(), outputs.as_str()),
        (Some(1), "release=false\n")
    );
    fs::remove_file(protection).unwrap();
    assert_eq!(dispatch().0, format!("release=true\nsha={sha}\n"));
}

#[test]
fn workflow_builds_before_gating_and_keeps_the_publish_guard() {
    let docs = yaml_rust2::YamlLoader::load_from_str(include_str!(
        "../../.github/workflows/release-on-need.yml"
    ))
    .unwrap();
    let steps = docs[0]["jobs"]["release"]["steps"].as_vec().unwrap();
    let index = |needle: &str| {
        steps
            .iter()
            .position(|s| s["run"].as_str().is_some_and(|cmd| cmd.contains(needle)))
            .unwrap()
    };
    let build = index("cargo build --locked -p careerbrew-xtask --bin release-checks");
    let gate = index("target/debug/release-checks gate ");
    let plan = index("target/debug/release-checks plan ");
    let publish = index("gh release create");
    assert!(build < gate && gate < plan && plan < publish);
    assert_eq!(steps[gate]["id"].as_str(), Some("gate"));
    assert_eq!(
        steps[plan]["if"].as_str(),
        Some("steps.gate.outputs.release == 'true'")
    );
    assert_eq!(
        steps[publish]["if"].as_str(),
        Some("steps.plan.outputs.needed == 'true'")
    );
    for step in [gate, plan] {
        assert!(steps[step]["run"]
            .as_str()
            .unwrap()
            .contains("--github-output \"$GITHUB_OUTPUT\""));
    }
}
