#![cfg(unix)]
#[path = "support/oracle.rs"]
mod oracle;
#[path = "support/report_renderer.rs"]
mod report_renderer;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn stub(dir: &Path, name: &str, body: &str) {
    let file = dir.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn isolated(dir: &Path, cmd: &mut Command) {
    let path = std::env::var("PATH").unwrap();
    cmd.env_clear()
        .current_dir(dir)
        .env("PATH", format!("{}:{path}", dir.display()))
        .env("HOME", dir)
        .env("WRAP_UP_SKILL", dir.join("wrap"))
        .env("NEW_PROJECT_SKILL", dir.join("audit"))
        .env_remove("CHECKUP_LOCAL_GATE");
}

#[test]
fn checkup_sections_and_result() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    stub(dir, ".venv/bin/python", "touch unexpected-call; exit 91");
    assert!(root().join("scripts/check.sh").is_file());
    for name in ["open-prs", "doctor", "hosted-gate", "metrics", "open-work"] {
        assert!(root().join(format!("scripts/{name}.sh")).is_file());
        stub(
            dir,
            &format!("scripts/{name}.sh"),
            &format!("echo {name}; test \"$FAIL\" != {name}"),
        );
    }
    stub(
        dir,
        "wrap/scripts/open-work.sh",
        "echo wrap; test \"$FAIL\" != wrap",
    );
    stub(dir,"gh","if [ \"$FAIL\" = issues ]; then printf 'offline\\nnext\\n' >&2; exit 1; fi; echo '- #1 task'");
    stub(
        dir,
        "cargo",
        r#"
[ "$7" = checkup-runs ] && [ "$8" = -- ] || exit 93
shift 8
case "$1" in
 last) echo "last check" ;;
 record) echo "$3" >result ;;
 *) exit 94 ;;
esac"#,
    );
    stub(
        dir,
        "scripts/report-html.sh",
        r#"
if [ "$FAIL" = page ]; then exit 1; fi
for file in "$2"/*; do echo "${file##*/}"; cat "$file"; done
echo "$1 $3 $4""#,
    );
    stub(
        dir,
        "scripts/native.sh",
        r#"
if [ "$1" = __telemetry-brief ]; then echo "telemetry: off (fixture)"; exit 0; fi
[ "$1" = __report-html ] || exit 92
shift
case "$1" in
 enabled) test "$PAGES" = on ;;
 html) shift; exec bash scripts/report-html.sh "$@" ;;
 *) exit 93 ;;
esac"#,
    );
    fs::create_dir_all(dir.join(".metrics")).unwrap();
    fs::write(dir.join(".metrics/events.jsonl"),"{\"story\":\"US-01\",\"ok\":false}\n{\"story\":\"US-01\",\"ok\":false}\n{\"story\":\"US-02\",\"ok\":true}\n").unwrap();
    fs::copy(
        root().join("scripts/checkup.sh"),
        dir.join("scripts/checkup.sh"),
    )
    .unwrap();
    for (pages, fail, ok) in [
        ("off", "", true),
        ("on", "doctor", false),
        ("on", "wrap", false),
        ("off", "hosted-gate", false),
        ("on", "issues", true),
        ("on", "page", true),
        ("off", "metrics", true),
    ] {
        let run = |cmd: &mut Command| {
            isolated(dir, cmd);
            let out = cmd.env("PAGES", pages).env("FAIL", fail).output().unwrap();
            assert!(!dir.join("unexpected-call").exists());
            assert_eq!(out.status.success(), ok, "{out:?}");
            assert_eq!(
                fs::read_to_string(dir.join("result")).unwrap(),
                if ok { "green\n" } else { "blocked\n" }
            );
            fs::remove_file(dir.join("result")).unwrap();
            out
        };
        let expected = run(Command::new("bash").arg("scripts/checkup.sh"));
        assert_eq!(
            run(&mut Command::new(env!("CARGO_BIN_EXE_repo-checkup"))),
            expected,
            "{pages} {fail}"
        );
    }
}

#[test]
fn upstream_failures_and_rate_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for response in [
        "echo HTTP 429 >&2; exit 1",
        "echo partial; exit 1",
        "echo '[]'",
    ] {
        stub(
            dir,
            "gh",
            &format!(
                r#"printf '%s\n' "$@" >args
{response}"#
            ),
        );
        let run = |cmd: &mut Command| {
            isolated(dir, cmd);
            let out = cmd
                .args(["example/core", "--timeout", "1"])
                .output()
                .unwrap();
            let args = fs::read_to_string(dir.join("args")).unwrap();
            fs::remove_file(dir.join("args")).unwrap();
            assert!(args.contains("--paginate\n--slurp"));
            assert!(out.stdout.is_empty());
            (out, args)
        };
        // What the retired scripts/watch-upstream.py printed and passed to gh.
        let reference = (
            oracle::expected("repo_monitor", dir),
            String::from_utf8(oracle::expected("repo_monitor", dir).stdout).unwrap(),
        );
        assert_eq!(
            run(&mut Command::new(env!("CARGO_BIN_EXE_watch-upstream"))),
            reference
        );
    }
}

// Each run has a fresh report store. Only the renderer and checkup are real.
fn report_fixture(dir: &Path) {
    let bin = report_renderer::binary();
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::create_dir_all(dir.join(".metrics")).unwrap();
    for script in ["scripts/checkup.sh", "scripts/report-html.sh"] {
        fs::copy(root().join(script), dir.join(script)).unwrap();
    }
    std::os::unix::fs::symlink(bin, dir.join("renderer")).unwrap();
    stub(
        dir,
        "target/release/careerbrew-native",
        r#"exec ./renderer "$@""#,
    );
    stub(dir, "scripts/native.sh", r#"exec ./renderer "$@""#);
    stub(dir, "uv", "touch unexpected-call; exit 91");
    stub(dir, ".venv/bin/python", "touch unexpected-call; exit 91");
    stub(
        dir,
        "cargo",
        r#"
[ "$7" = checkup-runs ] && [ "$8" = -- ] || exit 93
shift 8
if [ "$1" = last ]; then
  echo "last careerbrew checkup: Mon Oct 19 09:00 (blocked)"
  echo "  repo at abc1234: 2 commit(s) since, now at def5678"
fi"#,
    );
    stub(dir, "git", "exit 0");
    stub(dir, "gh", "echo '- #7 Synthetic issue'");
    for (script, body) in [
        ("open-prs", "echo none"),
        ("open-work", "echo none"),
        ("metrics", "echo 'step runs avg_s'"),
        (
            "doctor",
            r#"[ "$*" = --contributor ] || exit 96
echo 'FAIL  gitleaks missing -> fix: brew install gitleaks'
echo 'FAIL  .metrics/ missing -> fix: scripts/setup.sh'
exit 1"#,
        ),
        (
            "check",
            "touch local-gate-ran; echo 'check.sh: full gate passed'",
        ),
    ] {
        stub(dir, &format!("scripts/{script}.sh"), body);
    }
}

fn report_command(dir: &Path, command: &str) -> Command {
    let mut cmd = Command::new(command);
    isolated(dir, &mut cmd);
    cmd.env("CAREERBREW_HOME", dir.join("synthetic-home"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_EXTRA_KNOWLEDGE", "0")
        .env("DO_NOT_TRACK", "1")
        .env("XDG_STATE_HOME", dir.join("state"));
    cmd
}

#[test]
fn missing_home_hands_the_page_to_the_fallback_before_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    report_fixture(dir);
    stub(dir, "scripts/hosted-gate.sh", "echo passed");
    stub(
        dir,
        "scripts/native.sh",
        r#"
[ "$1" = __report-html ] || exit 91
[ ! -e .metrics/checkup.html ] && [ ! -e "$CAREERBREW_HOME/out/reports" ] || exit 92
if [ -n "$HOME" ]; then echo "$2" >>fallback; else echo "$2" >>initial; fi
exec ./renderer "$@""#,
    );
    let out = report_command(dir, env!("CARGO_BIN_EXE_repo-checkup"))
        .env_remove("HOME")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}"); // The synthetic doctor fails.
    assert_eq!(
        fs::read_to_string(dir.join("initial")).unwrap(),
        "enabled\nhtml\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("fallback")).unwrap(),
        "enabled\nhtml\n"
    );
    let page = fs::read(dir.join(".metrics/checkup.html")).unwrap();
    assert!(!page.is_empty());
    assert_eq!(
        page,
        fs::read(dir.join("synthetic-home/out/reports/latest.html")).unwrap()
    );
}

#[test]
fn checkup_log_renders_verdict_blockers_next_steps_and_escaped_output() {
    let checkup = include_str!("../../scripts/checkup.sh");
    assert!(checkup.contains("scripts/report-html.sh \"careerbrew checkup\""));
    assert!(checkup.contains(".metrics/checkup.html"));
    assert!(include_str!("../../.gitignore")
        .lines()
        .any(|s| s.trim().trim_matches('/') == ".metrics"));
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    report_fixture(dir);
    fs::write(
        dir.join("checkup.log"),
        r#"
== Open work
PR #3 has a red check
-> finish these first: conflicts, red checks

== Health
✗ node missing — fix: brew install node

== Gate
all passed <ok> & done

checkup: needs work (see above)
"#,
    )
    .unwrap();
    let out = report_command(dir, "/bin/bash")
        .args([
            "scripts/report-html.sh",
            "demo checkup",
            "checkup.log",
            "out/checkup.html",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(!dir.join("unexpected-call").exists());
    let page = fs::read_to_string(dir.join("out/checkup.html")).unwrap();
    for part in [
        "<strong>Verdict:</strong> needs work (see above)",
        "<li>Health</li>",
        "<li>finish these first: conflicts, red checks</li>",
        "all passed &lt;ok&gt; &amp; done",
        "prefers-color-scheme: dark",
    ] {
        assert!(page.contains(part), "{part}");
    }
}

#[test]
fn checkup_page_reports_the_gate_command_and_recovery_action() {
    use std::{process::Stdio, time::Duration};
    use wait_timeout::ChildExt;
    let success = "echo 'hosted-gate: main 0123abcd passed (run 42, push)'";
    let pending="echo 'hosted-gate: main 0123abcd pending: ci.yml run 9 is in_progress -> wait: gh run watch 9'; exit 1";
    let failed="echo 'hosted-gate: main 0123abcd failure (run 7, push) -> read it: gh run view 7 --log-failed'; exit 1";
    for (hosted, local, section, label, expected) in [
        (
            success,
            false,
            "done",
            "Gate passed",
            "scripts/hosted-gate.sh",
        ),
        (success, true, "done", "Gate passed", "scripts/check.sh"),
        (
            pending,
            false,
            "blockers",
            "Gate pending on main's tip",
            "gh run watch 9",
        ),
        (
            failed,
            false,
            "blockers",
            "Gate failed",
            "gh run view 7 --log-failed",
        ),
    ] {
        for native in [false, true] {
            // Only the shell supports the explicit local option. It runs a marker stub here.
            if local && native {
                continue;
            }
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            report_fixture(dir);
            let data = dir.join("synthetic-home");
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join(".plaintext"), "").unwrap();
            fs::write(data.join("sensitive-terms.txt"), "Quillfeather\n").unwrap();
            stub(
                dir,
                "scripts/metrics.sh",
                r#"echo "visible detail: Quillfeather private/hidden-note.txt $HOME/project" '"private/Amber Grove/leaf.txt" end detail'"#,
            );
            stub(dir, "scripts/hosted-gate.sh", hosted);
            let mut cmd = if native {
                report_command(dir, env!("CARGO_BIN_EXE_repo-checkup"))
            } else {
                let mut cmd = report_command(dir, "/bin/bash");
                cmd.arg("scripts/checkup.sh");
                cmd
            };
            if local {
                cmd.env("CHECKUP_LOCAL_GATE", "1");
            }
            let mut child = cmd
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
                panic!("checkup timed out");
            }
            // The synthetic doctor fails independently in all cases.
            let out = child.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert_eq!(dir.join("local-gate-ran").exists(), local);
            assert!(!dir.join("unexpected-call").exists());
            assert!(!data.join("telemetry.json").exists());
            let reports = data.join("out/reports");
            let latest = fs::read(reports.join("latest.json")).unwrap();
            let report: serde_json::Value = serde_json::from_slice(&latest).unwrap();
            assert_eq!(report["run"], "repo-checkup");
            let blockers = report["blockers"].as_array().unwrap();
            for label in ["Health: gitleaks missing", "Health: .metrics/ missing"] {
                assert!(
                    blockers.iter().any(|item| item["label"] == label),
                    "{label}"
                );
            }
            assert!(report["commands"]
                .to_string()
                .contains("scripts/doctor.sh --contributor"));
            let id = report["id"].as_str().unwrap();
            assert_eq!(
                latest,
                fs::read(reports.join(format!("{id}.json"))).unwrap()
            );
            let saved = fs::read_to_string(reports.join(format!("{id}.html"))).unwrap();
            for page in [
                &saved,
                &fs::read_to_string(reports.join("latest.html")).unwrap(),
                &fs::read_to_string(dir.join(".metrics/checkup.html")).unwrap(),
            ] {
                assert_eq!(page, &saved);
                assert!(page.contains("visible detail") && page.contains("end detail"));
                assert!(page.contains("pending: 0 event(s)"));
                for canary in [
                    "Quillfeather",
                    "private/",
                    "hidden-note.txt",
                    "Amber",
                    "Grove",
                    "leaf.txt",
                    dir.to_str().unwrap(),
                ] {
                    assert!(!page.contains(canary), "shareable page leaked {canary}");
                }
            }
            let previous = report["done"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == "last-run")
                .unwrap();
            assert!(previous["label"]
                .as_str()
                .unwrap()
                .starts_with("Last careerbrew checkup: Mon Oct 19"));
            let items = report[section].as_array().unwrap();
            let item = items
                .iter()
                .find(|item| item["label"] == label)
                .unwrap_or_else(|| panic!("missing {label}: {items:?}"));
            assert_eq!(item["command"], expected);
        }
    }
}
