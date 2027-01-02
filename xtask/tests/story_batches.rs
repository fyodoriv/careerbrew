//! Differential controls run only synthetic stories in throwaway repositories.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

#[derive(Debug, PartialEq)]
struct ResultSet {
    code: Option<i32>,
    lines: Vec<String>,
    err: Vec<u8>,
    runs: String,
    receipt: Option<Value>,
}

fn run(native: bool, share: &str, variant: &str, jobs: &str) -> ResultSet {
    batch(native, share, variant, jobs, false)
}

fn batch(native: bool, share: &str, variant: &str, jobs: &str, gate: bool) -> ResultSet {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["scripts", "docs", "tests/e2e"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for script in [
        "scripts/input-key.sh",
        "scripts/checksum.sh",
        "scripts/e2e.sh",
        "scripts/check.sh",
        "scripts/metrics.sh",
    ] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(script),
            root.join(script),
        )
        .unwrap();
    }
    fs::write(root.join(".gitignore"), ".metrics/\nruns\nbroken\n").unwrap();
    fs::write(root.join("docs/metrics.md"),"| 1 | A | tests/e2e/us-01-a.sh |\n| 2 | Again | tests/e2e/us-01-a.sh |\n| 3 | B | tests/e2e/us-02-b.sh |\n").unwrap();
    if variant != "empty" {
        for (name,body) in [
            ("01-a","# e2e: weight: 20\necho a >>runs\nif test -f broken; then echo error >&2; exit 42; fi\n"),
            ("02-b","# e2e: serial: isolation\necho b >>runs\n"),
            ("03-c","# e2e: weight: 30 slow\n# npx playwright\nbrowser_story() { :; }\necho c >>runs\ntest -z \"$E2E_SHARD\"\n"),
            ("04-d","echo d >>runs\necho 'slowest: 1.0 s a case'\necho hidden\n")
        ] {
            let body = if gate {
                format!("test -z \"$CHECK_STEPS$RUST_TEST_GROUP$E2E_SHARD\" || exit 44\n{body}")
            } else {
                body.to_owned()
            };
            fs::write(root.join(format!("tests/e2e/us-{name}.sh")),body).unwrap();
        }
    }
    match variant {
        "browser" => fs::write(root.join("tests/e2e/us-03-c.sh"), "npx playwright\n").unwrap(),
        "drift" => fs::write(root.join("tests/e2e/us-04-d.sh"), "touch changed\n").unwrap(),
        "fail" | "coverage" => fs::write(root.join("broken"), "").unwrap(),
        _ => {}
    }
    if variant != "outside" {
        assert!(Command::new("git")
            .current_dir(root)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .current_dir(root)
            .args(["add", "."])
            .status()
            .unwrap()
            .success());
    }
    let coverage = variant == "coverage";
    let mut cmd = if native {
        Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
    } else {
        Command::new("bash")
    };
    if gate {
        cmd.arg(if native {
            "gate-steps"
        } else {
            "scripts/check.sh"
        })
        .env("CHECK_STEPS", "e2e")
        .env("CHECK_EVALS", "0")
        .env("RUST_TEST_GROUP", "xtask");
    } else if coverage {
        if !native {
            cmd.arg("scripts/metrics.sh");
        }
        cmd.arg("capability-coverage");
        fs::create_dir(root.join(".metrics")).unwrap();
        fs::write(
            root.join(".metrics/e2e-results.json"),
            r#"{"key":"stale","results":{"tests/e2e/us-01-a.sh":"ok"}}"#,
        )
        .unwrap();
    } else {
        cmd.arg(if native { "e2e" } else { "scripts/e2e.sh" });
    }
    let out = cmd
        .current_dir(root)
        .env("E2E_SHARD", share)
        .env("E2E_JOBS", jobs)
        .env("HEAVY_RUN_HELD", "1")
        .env("CAREERBREW_NATIVE_TOOLS", "0")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    if gate {
        let events = fs::read_to_string(root.join(".metrics/events.jsonl")).unwrap();
        let event: Value = serde_json::from_str(&events).unwrap();
        assert_eq!(event["name"], "e2e");
        assert_eq!(event["ok"], out.status.success());
        assert!(event.get("cached").is_none());
    }
    let mut lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            {
                if s.starts_with("e2e: ok ") || s.starts_with("e2e: FAIL ") {
                    s.split(" (").next().unwrap()
                } else {
                    s
                }
            }
            .to_owned()
        })
        .collect();
    let mut runs = fs::read_to_string(root.join("runs")).unwrap_or_default();
    if jobs != "1" {
        assert!(runs.ends_with("b\n"));
        let mut order: Vec<_> = runs.lines().collect();
        order.sort();
        runs = order.join(",");
        lines.sort();
    }
    let receipt = fs::read(root.join(".metrics/e2e-results.json"))
        .ok()
        .map(|r| serde_json::from_slice(&r).unwrap());
    ResultSet {
        code: out.status.code(),
        lines,
        err: out.stderr,
        runs,
        receipt,
    }
}

#[test]
fn schedule_and_cache() {
    for variant in [
        "ok", "outside", "drift", "fail", "empty", "browser", "coverage",
    ] {
        let actual = run(true, "", variant, "1");
        assert_eq!(actual, run(false, "", variant, "1"), "{variant}");
        if variant == "ok" {
            assert_eq!(actual.runs, "c\na\nd\nb\n");
            assert!(actual.lines.iter().any(|l| l == "slowest: 1.0 s a case"));
            assert!(!actual.lines.iter().any(|l| l == "hidden"));
            assert!(actual.receipt.is_some());
        }
        if variant == "drift" || variant == "outside" {
            assert!(actual.receipt.is_none());
        }
        if variant == "coverage" {
            assert_eq!(actual.runs, "a\nb\n");
            assert_eq!(actual.code, Some(1));
        }
    }
    assert_eq!(run(true, "", "ok", "2"), run(false, "", "ok", "2"));
}

#[test]
fn weighted_shares() {
    for share in ["1/2", "2/2", "5/5", "2/1", "01/2", "x"] {
        let result = run(true, share, "ok", "1");
        assert!(result.receipt.is_none());
        assert_eq!(result, run(false, share, "ok", "1"), "{share}");
    }
}

#[test]
fn gate_runs_only_selected_shares_and_preserves_failures() {
    for (share, variant) in [
        ("", "ok"),
        ("", "fail"),
        ("", "drift"),
        ("", "empty"),
        ("", "browser"),
        ("1/2", "ok"),
        ("2/2", "ok"),
        ("5/5", "ok"),
        ("2/1", "ok"),
    ] {
        let actual = batch(true, share, variant, "1", true);
        let expected = batch(false, share, variant, "1", true);
        assert_eq!(actual, expected, "{share} {variant}");
        if variant == "ok" && share != "2/1" {
            assert_eq!(actual.code, Some(0));
        } else if variant == "fail" {
            assert_eq!(actual.code, Some(1));
            assert!(String::from_utf8(actual.err)
                .unwrap()
                .contains("story exit status: 42"));
        }
    }
}

// Each scenario owns its checkout and a sibling directory for external
// inputs and run logs. This keeps the logs out of the repository key.
struct Stories {
    dir: tempfile::TempDir,
    native: bool,
}

const WEB: &str = "browser_story() { :; }\nbrowser_story\n# npx playwright test\n";

impl Stories {
    fn new(native: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        for sub in ["tests/e2e", "docs", "scripts"] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        for script in ["e2e.sh", "metrics.sh", "checksum.sh", "input-key.sh"] {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../scripts")
                    .join(script),
                root.join("scripts").join(script),
            )
            .unwrap();
        }
        fs::create_dir(dir.path().join("bin")).unwrap();
        Self { dir, native }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("repo")
    }

    fn story(&self, name: &str, body: &str) {
        fs::write(
            self.root().join("tests/e2e").join(name),
            format!("#!/usr/bin/env bash\nset -euo pipefail\n{body}\n"),
        )
        .unwrap();
    }

    fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .current_dir(self.root())
            .env("HOME", self.dir.path())
            .env(
                "PATH",
                format!("{}/bin:/usr/bin:/bin", self.dir.path().display()),
            )
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("SHARED", self.dir.path());
        cmd
    }

    fn git(&self, args: &[&str]) {
        let out = self
            .command("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.com",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    fn run(&self, jobs: u8, coverage: bool, fresh: bool, expected: i32) -> (String, String) {
        use std::{process::Stdio, time::Duration};
        use wait_timeout::ChildExt;
        let mut cmd = if self.native {
            self.command(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        } else {
            self.command("bash")
        };
        if coverage {
            if !self.native {
                cmd.arg("scripts/metrics.sh");
            }
            cmd.arg("capability-coverage");
        } else {
            cmd.arg(if self.native { "e2e" } else { "scripts/e2e.sh" });
        }
        if fresh {
            cmd.env("NO_CACHE", "1");
        }
        let mut child = cmd
            .env("E2E_JOBS", jobs.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(Duration::from_secs(120))
            .unwrap()
            .is_none()
        {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("synthetic story run timed out");
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected),
            "native={}: {out:?}",
            self.native
        );
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    fn passed(&self, jobs: u8, count: usize) {
        let (out, _) = self.run(jobs, false, false, 0);
        assert!(
            out.contains(&format!("e2e: {count} file(s) passed")),
            "{out}"
        );
    }

    fn order(&self) -> String {
        fs::read_to_string(self.dir.path().join("order")).unwrap()
    }
}

#[test]
fn parallel_workers_overlap_for_cli_and_browser_stories() {
    for native in [false, true] {
        for (first, second) in [("", ""), (WEB, WEB), (WEB, "")] {
            let s = Stories::new(native);
            for (name, prefix, me, other) in [
                ("us-01-a.sh", first, "a", "b"),
                ("us-02-b.sh", second, "b", "a"),
            ] {
                s.story(
                    name,
                    &format!(
                        r#"{prefix}touch "$SHARED/{me}.up"
for ((i=0; i<300; i++)); do
  test -e "$SHARED/{other}.up" && exit 0
  sleep 0.1
done
exit 1"#
                    ),
                );
            }
            s.passed(4, 2);
        }
    }
}

#[test]
fn browser_priority_serial_isolation_and_single_worker_order() {
    let directives = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/e2e/us-59-pm-update.sh"),
    )
    .unwrap()
    .lines()
    .filter(|l| l.starts_with("# e2e:"))
    .collect::<Vec<_>>()
    .join("\n");
    for native in [false, true] {
        let s = Stories::new(native);
        s.story("us-01-cli.sh", r#"echo cli >> "$SHARED/order""#);
        s.story(
            "us-02-web.sh",
            &format!(r#"{WEB}echo web >> "$SHARED/order""#),
        );
        s.passed(1, 2);
        assert_eq!(s.order(), "web\ncli\n");

        let s = Stories::new(native);
        for (name, prefix, label) in [
            (
                "us-01-alone.sh",
                format!("# e2e: serial: alone\n{WEB}"),
                "s",
            ),
            ("us-02-web.sh", WEB.to_owned(), "w"),
            ("us-03-cli.sh", String::new(), "c"),
        ] {
            s.story(
                name,
                &format!(
                    r#"{prefix}echo "start {label}" >> "$SHARED/order"
sleep 1
echo "end {label}" >> "$SHARED/order""#
                ),
            );
        }
        s.passed(4, 3);
        assert!(s.order().ends_with("start s\nend s\n"));

        let s = Stories::new(native);
        s.story(
            "us-59-pm-update.sh",
            &format!(
                r#"{directives}
{WEB}test -f "$SHARED/peer-finished""#
            ),
        );
        s.story("us-99-peer.sh", r#"touch "$SHARED/peer-finished""#);
        s.passed(1, 2);

        let s = Stories::new(native);
        for i in 1..=3 {
            s.story(
                &format!("us-0{i}-s.sh"),
                &format!(r#"echo {i} >> "$SHARED/order""#),
            );
        }
        s.passed(1, 3);
        assert_eq!(s.order(), "1\n2\n3\n");
    }
}

#[test]
fn failures_keep_their_logs_status_and_attribution() {
    for native in [false, true] {
        let s = Stories::new(native);
        s.story("us-01-web.sh", "# npx playwright test\ntrue");
        let (_, err) = s.run(4, false, false, 1);
        assert!(err.contains("us-01-web.sh runs Playwright without browser_story"));
        assert!(err.contains("fix: call browser_story"));

        let s = Stories::new(native);
        s.story("us-01-ok.sh", "echo passing-noise");
        s.story("us-02-bad.sh", "echo why it broke; exit 1");
        s.story("us-03-after.sh", r#"touch "$SHARED/after-ran""#);
        let (out, err) = s.run(4, false, false, 1);
        assert!(s.dir.path().join("after-ran").is_file());
        assert!(err.contains("e2e: 1 of 3 file(s) failed: tests/e2e/us-02-bad.sh"));
        assert!(err.contains("why it broke"));
        assert!(!format!("{out}{err}").contains("passing-noise"));

        let s = Stories::new(native);
        s.story("us-01-silent.sh", "exit 37");
        assert!(s
            .run(4, false, false, 1)
            .1
            .contains("story exit status: 37"));
        s.story("us-02-noisy.sh", "echo synthetic failure; exit 19");
        s.story(
            "us-03-serial.sh",
            "# e2e: serial: synthetic control\nexit 23",
        );
        s.story("us-04-success.sh", "echo passing output");
        let (_, err) = s.run(4, false, false, 1);
        for line in [
            "us-01-silent.sh\nstory exit status: 37\n",
            "us-02-noisy.sh\nstory exit status: 19\nsynthetic failure\n",
            "us-03-serial.sh\nstory exit status: 23\n",
        ] {
            assert!(
                err.contains(&format!("---- log of tests/e2e/{line}")),
                "{err}"
            );
        }
        assert!(
            !err.contains("passing output") && !err.contains("log of tests/e2e/us-04-success.sh")
        );
    }
}

// The hosted report of #2246: it counts the stories that need no Python, and it never gates.
#[test]
fn the_run_without_python_counts_and_restores_the_venv() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in [
        "scripts",
        "tests/e2e",
        ".venv/bin",
        "system",
        "target/release",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for file in ["scripts/e2e.sh", "tests/e2e/lib.sh"] {
        fs::copy(repo.join(file), root.join(file)).unwrap();
    }
    let program = |file: &str, body: &str| {
        fs::write(root.join(file), body).unwrap();
        fs::set_permissions(root.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    };
    program(".venv/bin/python", "#!/bin/sh\n");
    program(".venv/bin/python3.12", "#!/bin/sh\n");
    program("system/python3", "#!/bin/sh\necho real\n");
    program("target/release/careerbrew-native", "#!/bin/sh\nexit 64\n");
    fs::write(
        root.join("tests/e2e/handovers.tsv"),
        "us-04-listed\twork standup\tno sentence\n",
    )
    .unwrap();
    // Each story but the first drops the status of its Python, so each one passes and must not count.
    let system = root.join("system/python3");
    for (name, body) in [
        ("us-01-native", "true".to_owned()),
        ("us-02-path", "python3 -c pass || true".to_owned()),
        ("us-03-absolute", format!("{} || true", system.display())),
        (
            "us-04-listed",
            "source \"$(dirname \"$0\")/lib.sh\"\ncb work standup || true".to_owned(),
        ),
        ("us-05-venv", ".venv/bin/python || true".to_owned()),
        ("us-06-version", ".venv/bin/python3.12 || true".to_owned()),
    ] {
        fs::write(
            root.join(format!("tests/e2e/{name}.sh")),
            format!("{body}\n"),
        )
        .unwrap();
    }
    let start = |ci: &str| {
        Command::new("bash")
            .arg("scripts/e2e.sh")
            .current_dir(root)
            .env("CI", ci)
            .env("E2E_NO_PYTHON", "1")
            .env("E2E_NO_PYTHON_DIRS", root.join("system"))
            .env("E2E_SHARD", "")
            .env("E2E_STORIES", "")
            .env("HEAVY_RUN_HELD", "1")
            .env_remove("GITHUB_STEP_SUMMARY")
            .env_remove("CAREERBREW_NATIVE")
            .env_remove("CAREERBREW_NATIVE_BIN")
            .output()
            .unwrap()
    };
    let out = start("true");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("e2e: 1 of 6 story file(s) pass without Python"),
        "{text}"
    );
    for name in [
        "us-02-path",
        "us-03-absolute",
        "us-04-listed",
        "us-05-venv",
        "us-06-version",
    ] {
        assert!(
            text.contains(&format!("---- tests/e2e/{name}.sh used Python: left out")),
            "{name}: {text}"
        );
    }
    assert_eq!(
        fs::read_to_string(&system).unwrap(),
        "#!/bin/sh\necho real\n"
    );
    assert_eq!(
        fs::read_to_string(root.join(".venv/bin/python")).unwrap(),
        "#!/bin/sh\n"
    );
    assert!(!root.join(".venv/bin/careerbrew").exists());
    assert!(!root.join(".metrics/e2e-results.json").exists());
    // Off CI it must not move the owner's .venv.
    assert_eq!(start("").status.code(), Some(2));
    assert!(root.join(".venv/bin/python").is_file());
}

// The caller swallows 127. A passing story alone cannot prove independence.
fn blocked_start(serial: bool, launch: &str, outside: bool) -> String {
    blocked_start_in(serial, launch, outside, true)
}

fn blocked_start_in(serial: bool, launch: &str, outside: bool, procfs: bool) -> String {
    use std::os::unix::fs::PermissionsExt;
    let s = Stories::new(false);
    let root = s.root();
    if !procfs {
        // Exercise the macOS case on Linux without changing the host or the real runner.
        let script = root.join("scripts/e2e.sh");
        let source = fs::read_to_string(&script).unwrap();
        fs::write(script, source.replace("/proc/", "/missing-proc/")).unwrap();
    }
    fs::create_dir_all(root.join(".venv/bin")).unwrap();
    fs::write(root.join(".venv/bin/python"), "original").unwrap();
    s.story("us-01-clean.sh", "true");
    let mark = if serial { "# e2e: serial: control" } else { "" };
    let call = format!("{launch} .venv/bin/python synthetic-argument || echo $? > status\n");
    let caller = if outside {
        // A worker outside both stories cannot claim a story by name.
        let wrapper = s.dir.path().join("bin/xargs");
        fs::write(
            &wrapper,
            format!("#!/bin/bash\n{call}exec /usr/bin/xargs \"$@\"\n"),
        )
        .unwrap();
        fs::set_permissions(wrapper, fs::Permissions::from_mode(0o755)).unwrap();
        "true\n".to_owned()
    } else {
        call
    };
    s.story("us-02-caller.sh", &format!("{mark}\n{caller}"));
    let out = s
        .command("bash")
        .arg("scripts/e2e.sh")
        .env("TMPDIR", s.dir.path())
        .env("CI", "true")
        .env("HEAVY_RUN_HELD", "1")
        .env("E2E_NO_PYTHON", "1")
        .env("E2E_JOBS", if serial { "1" } else { "2" })
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(fs::read_to_string(root.join("status")).unwrap(), "127\n");
    assert_eq!(
        fs::read_to_string(root.join(".venv/bin/python")).unwrap(),
        "original"
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.stderr.is_empty() && !text.contains("synthetic-argument"));
    for name in ["us-01-clean", "us-02-caller"] {
        assert!(text.contains(&format!("e2e: ok tests/e2e/{name}.sh ")));
    }
    text
}

#[test]
fn shell_startup_cannot_hide_a_blocked_start() {
    let text = blocked_start(
        false,
        r#"echo 'exit 127' > startup
BASH_ENV="$PWD/startup""#,
        false,
    );
    assert!(
        text.contains("e2e: 1 of 2 story file(s) pass without Python"),
        "{text}"
    );
    assert!(text.contains("---- tests/e2e/us-02-caller.sh used Python: left out"));
}

#[test]
fn the_inherited_descriptor_works_without_procfs() {
    let text = blocked_start_in(false, "env -i", false, false);
    assert!(
        text.contains("e2e: 1 of 2 story file(s) pass without Python"),
        "{text}"
    );
    assert!(text.contains("---- tests/e2e/us-02-caller.sh used Python: left out"));
    for (launch, outside) in [
        ("E2E_STORY=us-01-clean", false),
        ("E2E_STORY=us-01-clean", true),
        (r#"env -i /bin/bash -c 'exec 198>&-; "$@"' nested"#, false),
    ] {
        let text = blocked_start_in(false, launch, outside, false);
        assert!(text.contains("e2e: 0 of 2 story file(s) pass without Python"));
        assert!(text.contains("no story file counts"));
    }
}

#[test]
fn cleared_environment_costs_only_the_calling_story() {
    let reports = [
        blocked_start(true, r#"env -i /bin/sh -c '"$@"' nested"#, false),
        blocked_start(false, r#"env -i /bin/sh -c '"$@"' nested"#, false),
        // Only Linux exposes the worker's descriptor after a launcher closes its copy.
        #[cfg(target_os = "linux")]
        blocked_start(
            false,
            r#"env -i /bin/bash -c 'exec 198>&-; "$@"' nested"#,
            false,
        ),
    ];
    for text in &reports {
        assert!(
            text.contains("e2e: 1 of 2 story file(s) pass without Python"),
            "{reports:?}"
        );
        assert!(text.contains("---- tests/e2e/us-02-caller.sh used Python: left out"));
        assert_eq!(text.matches("used Python: left out").count(), 1);
    }
}

#[test]
fn an_unverified_start_invalidates_the_whole_share() {
    for (launch, outside) in [
        ("env -i", true),
        ("E2E_STORY=us-01-clean", true),
        ("E2E_STORY=us-01-clean", false),
        ("E2E_STORY=us-99-unknown", false),
        ("E2E_STORY=../synthetic-label", false),
        (
            r#"env -i /bin/bash -c 'exec 198>/dev/null; "$@"' nested"#,
            false,
        ),
    ] {
        let text = blocked_start(false, launch, outside);
        assert!(text.contains("e2e: 0 of 2 story file(s) pass without Python"));
        assert!(text.contains("no story file counts"));
        assert!(!text.contains("synthetic-label"));
    }
}

#[test]
fn an_unlisted_hand_over_fails_the_story_that_drops_its_status() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["scripts", "tests/e2e", ".venv/bin", "target/release"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for file in ["scripts/e2e.sh", "tests/e2e/lib.sh"] {
        fs::copy(repo.join(file), root.join(file)).unwrap();
    }
    for (file, body) in [
        (
            "target/release/careerbrew-native",
            "#!/bin/sh\nprintf 'refused: possible causes; it may be none of these:\\n' >&2\nexit 64\n",
        ),
        (".venv/bin/careerbrew", "#!/bin/sh\n"),
    ] {
        fs::write(root.join(file), body).unwrap();
        fs::set_permissions(root.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(
        root.join("tests/e2e/handovers.tsv"),
        "us-01-listed\twork standup --rows\tpossible causes\n\
         us-02-other\twork standup --rows\tpossible causes\n",
    )
    .unwrap();
    for (name, command) in [
        ("us-01-listed", "cb work standup --rows r1.json"),
        (
            "us-02-other",
            "out=\"$(cb work standup --talk 'A talk' 2>&1 || true)\"",
        ),
    ] {
        fs::write(
            root.join(format!("tests/e2e/{name}.sh")),
            format!("source \"$(dirname \"$0\")/lib.sh\"\n{command}\n"),
        )
        .unwrap();
    }
    let out = Command::new("bash")
        .arg("scripts/e2e.sh")
        .current_dir(root)
        .env("CI", "true")
        .env("E2E_SHARD", "")
        .env("E2E_STORIES", "")
        .env("HEAVY_RUN_HELD", "1")
        .env_remove("CAREERBREW_NATIVE")
        .env_remove("CAREERBREW_NATIVE_BIN")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("1 of 2 file(s) failed: tests/e2e/us-02-other.sh"),
        "{text}"
    );
    assert!(
        text.contains("us-02-other\twork standup --talk\tpossible causes"),
        "{text}"
    );
}

// True when a ledger row of the command of `shape` holds the sentence `why`.
fn a_row_of_the_command_says(ledger: &str, shape: &str, why: &str) -> bool {
    let words: Vec<&str> = shape
        .strip_prefix("web-seed ")
        .unwrap_or(shape)
        .split_whitespace()
        .filter(|word| !word.starts_with("--"))
        .collect();
    let names: Vec<String> = (1..=words.len()).map(|n| words[..n].join(".")).collect();
    csv::Reader::from_reader(ledger.as_bytes())
        .records()
        .map(Result::unwrap)
        .any(|row| {
            &row[1] == why
                && row[0]
                    .split(';')
                    .any(|command| command == "*" || names.iter().any(|name| name == command))
        })
}

// Each reason of the list is a fixed word or a sentence of the ledger row of its command.
#[test]
fn the_hand_over_list_names_only_ledger_sentences() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let ledger = fs::read_to_string(repo.join("config/handover-ledger.csv")).unwrap();
    let list = fs::read_to_string(repo.join("tests/e2e/handovers.tsv")).unwrap();
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [story, shape, why] = fields[..] else {
            panic!("3 tab-separated fields: {line}");
        };
        assert!(
            story == "web-seed" || repo.join(format!("tests/e2e/{story}.sh")).is_file(),
            "{line}"
        );
        assert!(
            ["possible causes", "no sentence", "streamed", "by itself"].contains(&why)
                || a_row_of_the_command_says(&ledger, shape, why),
            "{line}"
        );
    }
}

// `growth()` of tests/e2e/lib.sh reads a field as Python's json.dumps printed it.
#[test]
fn a_story_field_keeps_the_key_order_and_spacing_of_python() {
    use std::io::Write;
    let field = |name: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_story-data"))
            .args(["field", name])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(br#"{"growth":{"share":{"now":25,"before":0},"goal":null},"token":"t-1"}"#)
            .unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    assert_eq!(
        field("growth"),
        "{\"share\": {\"now\": 25, \"before\": 0}, \"goal\": null}\n"
    );
    assert_eq!(field("token"), "t-1\n");
    assert_eq!(field("absent"), "\n");
}

#[test]
fn only_a_complete_input_sentence_for_the_command_counts() {
    let ledger = "command,input,where\nwork.standup,\"A talk, refused.\",x\n*,No home.,x\n";
    let says = |shape, why| a_row_of_the_command_says(ledger, shape, why);
    assert!(says("work standup --talk", "A talk, refused."));
    assert!(says("web-seed work standup --rows", "A talk, refused."));
    assert!(says("work check", "No home."));
    assert!(!says("work standup --talk", "A talk, refused"));
    assert!(!says("work standup --talk", "work.standup"));
    assert!(!says("work check --talk", "A talk, refused."));
}

#[test]
fn unavailable_shell_worker_status_never_prints_receipt_contents() {
    use std::os::unix::fs::PermissionsExt;
    for body in [
        "exit 0",
        r#"echo synthetic-canary > "$E2E_LOGS/us-01-unstarted.status"
echo FAIL > "$E2E_LOGS/us-01-unstarted.result""#,
    ] {
        let s = Stories::new(false);
        s.story("us-01-unstarted.sh", "exit 0");
        let xargs = s.dir.path().join("bin/xargs");
        fs::write(&xargs, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(xargs, fs::Permissions::from_mode(0o755)).unwrap();
        let (out, err) = s.run(1, false, false, 1);
        assert!(err.contains("story exit status: unavailable"));
        assert!(!format!("{out}{err}").contains("synthetic-canary"));
    }
}

const STORY_A: &str = r#"echo a >> "$SHARED/runs""#;

impl Stories {
    fn project(native: bool, tracked: bool) -> Self {
        let s = Self::new(native);
        s.story("us-01-a.sh", STORY_A);
        s.story(
            "us-02-b.sh",
            r#"echo b >> "$SHARED/runs"
test ! -e "$SHARED/broken""#,
        );
        fs::write(s.root().join(".gitignore"), ".metrics/\n").unwrap();
        fs::write(s.root().join("notes.txt"), "one\n").unwrap();
        fs::write(s.root().join("docs/metrics.md"),"| 1 | A | `tests/e2e/us-01-a.sh` |\n| 2 | Again | `tests/e2e/us-01-a.sh` |\n| 3 | B | `tests/e2e/us-02-b.sh` |\n").unwrap();
        if tracked {
            s.git(&["init", "-q", "-b", "main"]);
            s.git(&["add", "."]);
            s.git(&["commit", "-qm", "fixture"]);
        }
        s
    }

    fn key(&self) -> String {
        let out = self
            .command("bash")
            .arg("scripts/input-key.sh")
            .output()
            .unwrap();
        assert!(out.status.success() && !out.stdout.is_empty(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn saved(&self) -> std::path::PathBuf {
        self.root().join(".metrics/e2e-results.json")
    }

    fn check_record(&self, b: &str) {
        let saved: Value = serde_json::from_slice(&fs::read(self.saved()).unwrap()).unwrap();
        assert_eq!(
            saved,
            serde_json::json!({"key":self.key(),"results":{
                "tests/e2e/us-01-a.sh":"ok","tests/e2e/us-02-b.sh":b
            }})
        );
    }

    fn coverage(&self, fresh: bool, score: &str) {
        let runs = self.dir.path().join("runs");
        fs::write(&runs, "").unwrap();
        let ok = score == "3/3";
        let (out, _) = self.run(2, true, fresh, if ok { 0 } else { 1 });
        assert_eq!(
            out.lines().last().unwrap(),
            format!("capability-coverage: {score}")
        );
        assert!(out.contains("ran 2 distinct story file(s)"));
        if !ok {
            assert!(out.contains("FAIL  capability 3 (tests/e2e/us-02-b.sh)"));
        }
        let log = fs::read_to_string(runs).unwrap();
        let mut calls = log.split_whitespace().collect::<Vec<_>>();
        calls.sort();
        assert_eq!(calls, ["a", "b"]);
    }
}

#[test]
fn coverage_rechecks_external_inputs_even_with_matching_saved_results() {
    use std::io::Write;
    for native in [false, true] {
        let s = Stories::project(native, true);
        let external = s.dir.path().join("broken");
        assert!(!external.starts_with(s.root()));
        s.passed(2, 2);
        let key = s.key();
        s.check_record("ok");
        s.coverage(false, "3/3");
        s.coverage(true, "3/3");
        fs::write(&external, "").unwrap();
        assert_eq!(s.key(), key);
        s.coverage(false, "2/3");
        assert_eq!(s.key(), key);
        s.run(2, false, false, 1);
        s.check_record("fail");
        fs::remove_file(&external).unwrap();
        s.coverage(false, "3/3");

        let mut metrics = fs::OpenOptions::new()
            .append(true)
            .open(s.root().join("docs/metrics.md"))
            .unwrap();
        writeln!(metrics, "| 4 | Again | `tests/e2e/us-02-b.sh` |").unwrap();
        fs::write(external, "").unwrap();
        s.coverage(false, "2/4");
    }
}

#[test]
fn edited_tracked_untracked_and_story_files_require_fresh_coverage() {
    for native in [false, true] {
        for change in ["edit", "untracked", "story"] {
            let s = Stories::project(native, true);
            s.passed(2, 2);
            let key = s.key();
            match change {
                "edit" => fs::write(s.root().join("notes.txt"), "two\n").unwrap(),
                "untracked" => fs::write(s.root().join("extra.txt"), "new\n").unwrap(),
                _ => s.story("us-01-a.sh", &format!("{STORY_A}\ntrue")),
            }
            assert_ne!(s.key(), key);
            s.coverage(false, "3/3");
        }
    }
}

#[test]
fn changed_or_unavailable_repository_keys_prevent_recording() {
    for native in [false, true] {
        let s = Stories::project(native, true);
        s.story(
            "us-01-a.sh",
            &format!("{STORY_A}\necho during >> notes.txt"),
        );
        s.git(&["commit", "-qam", "mutating story"]);
        s.passed(2, 2);
        assert!(!s.saved().exists());

        let s = Stories::project(native, false);
        s.passed(2, 2);
        assert!(!s.saved().exists());
        s.coverage(false, "3/3");
    }
}
