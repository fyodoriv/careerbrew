#![cfg(unix)]
#[path = "support/oracle.rs"]
mod oracle;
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
    for name in ["open-prs", "doctor", "hosted-gate", "metrics", "open-work"] {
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
        ".venv/bin/python",
        r#"
case "$3" in
 enabled) test "$PAGES" = on ;;
 last) echo "last check" ;;
 record) echo "$5" >result ;;
 *) echo "telemetry summary" ;;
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
