use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const OK: &str = "42\tcompleted\tsuccess\n";
const TIP: &str = "abcdef1234567890abcdef1234567890abcdef12";

fn compare(probe: &str, first: &str, second: &str, code: i32, expected: i32) {
    let tmp = tempfile::tempdir().unwrap();
    let gh = tmp.path().join("gh");
    let args = tmp.path().join("args");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if code != -1 {
        fs::write(
            &gh,
            r#"#!/bin/sh
echo "$@" >> "$ARGS"
case "$*" in *public-readiness.yml*) printf '%s' "$SECOND";; *) printf '%s' "$FIRST";; esac
exit "$CODE"
"#,
        )
        .unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::os::unix::fs::symlink("/usr/bin/dirname", tmp.path().join("dirname")).unwrap();
    std::os::unix::fs::symlink("/usr/bin/head", tmp.path().join("head")).unwrap();
    let run = |native| {
        fs::write(&args, "").unwrap();
        let mut cmd = if native {
            let mut c = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
            c.arg(probe);
            c
        } else {
            let mut c = Command::new("/bin/bash");
            c.arg(format!("scripts/{probe}.sh"));
            c
        };
        let out = cmd
            .current_dir(root)
            .env_clear()
            .env("PATH", tmp.path())
            .env("ARGS", &args)
            .env("HOSTED_GATE_BRANCH", "test-branch")
            .env("HOSTED_GATE_TIP", TIP)
            .env("FIRST", first)
            .env("SECOND", second)
            .env("CODE", code.to_string())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        (out, fs::read_to_string(&args).unwrap())
    };
    let old = run(false);
    assert_eq!(run(true), old);
    if probe == "hosted-gate" && code == 0 {
        assert_eq!(old.1.lines().count(), 2);
        assert!(old
            .1
            .lines()
            .all(|l| l.contains(&format!("--branch test-branch --event push --commit {TIP}"))));
    }
}

#[test]
fn both_pushes_must_pass_on_the_tip() {
    for (ci, ready, code, expected) in [
        (OK, OK, 0, 0),
        ("", OK, 0, 1),
        ("11\tin_progress\t-\n10\tcompleted\tsuccess", OK, 0, 1),
        (
            "13\tcompleted\tcancelled\n12\tcompleted\tskipped\n",
            OK,
            0,
            1,
        ),
        (
            "13\tcompleted\tcancelled\n12\tcompleted\tfailure\n",
            OK,
            0,
            1,
        ),
        ("13\tcompleted\tskipped\n12\tcompleted\tsuccess\n", OK, 0, 0),
        (OK, "22\tcompleted\tfailure\n", 0, 1),
        ("11\tqueued\t-\n", "22\tcompleted\tfailure\n", 0, 1),
        ("", OK, 1, 1),
        ("", OK, -1, 1),
    ] {
        compare("hosted-gate", ci, ready, code, expected);
    }
}

#[test]
fn open_pr_next_actions_and_lookup_errors() {
    for (rows,code,expected) in [
        ("",0,0),
        ("1\tfalse\tMERGEABLE\tone\t2026-01-01\tA change\n2\ttrue\tCONFLICTING\ttwo\t2026-01-02\tAnother change\n",0,1),
        ("3\ttrue\tUNKNOWN\tthree\t2026-01-03\tDraft\n4\tfalse\tCONFLICTING\tfour\t2026-01-04\tReady\n",0,1),
        ("unavailable\nmore info",1,2),
        ("",-1,2),
    ] { compare("open-prs",rows,"",code,expected); }
}
