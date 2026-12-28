//! Exercise the checkup history command with a synthetic checkout and a separate state home.
#![cfg(unix)]
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const BIN: &str = env!("CARGO_BIN_EXE_checkup-runs");
const FIRST: &str = "2026-10-19T09:00+00:00";

fn isolated(root: &Path, program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear()
        .env("HOME", root.join("home"))
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .env("XDG_STATE_HOME", root.join("state"))
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(root.join("synthetic")),
        )
        .env("CAREERBREW_NOW", FIRST)
        .env("TZ", "UTC")
        .current_dir(root);
    cmd
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = isolated(repo, "git")
        .args([
            "-c",
            "user.name=Example",
            "-c",
            "user.email=test@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit(repo: &Path, parent: Option<&str>) -> String {
    let tree = git(repo, &["write-tree"]);
    let mut args = vec!["commit-tree", &tree, "-m", "test: synthetic history"];
    if let Some(id) = parent {
        args.extend(["-p", id]);
    }
    let id = git(repo, &args);
    git(repo, &["update-ref", "HEAD", &id]);
    id
}

fn stub(root: &Path, name: &str, body: &str) {
    let path = root.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_shell_prints_the_previous_run_and_counts_commits_before_recording() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let repo = root.join("repo");
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::write(
        repo.join("scripts/checkup.sh"),
        include_str!("../../../scripts/checkup.sh"),
    )
    .unwrap();
    for name in [
        "open-prs",
        "open-work",
        "metrics",
        "hosted-gate",
        "report-html",
    ] {
        stub(&repo, &format!("scripts/{name}.sh"), "exit 0");
    }
    stub(&repo, "scripts/doctor.sh", "exit 1");
    stub(root, "gh", "exit 0");
    stub(root, "uv", "exit 0");
    stub(
        root,
        "cargo",
        r#"[ "$7" = checkup-runs ] && [ "$8" = -- ] || exit 93
shift 8
exec "$HISTORY" "$@""#,
    );
    git(&repo, &["init", "-q"]);
    let first = commit(&repo, None);
    let old = git(&repo, &["rev-parse", "--short", "HEAD"]);
    let run = |stamp: &str| {
        let output = isolated(root, "bash")
            .current_dir(&repo)
            .env("HISTORY", BIN)
            .env("CAREERBREW_NOW", stamp)
            .arg("scripts/checkup.sh")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    assert!(run(FIRST).contains("no earlier careerbrew checkup on this machine"));
    let record = root.join("state/checkups/careerbrew.json");
    let read = || serde_json::from_slice::<Value>(&fs::read(&record).unwrap()).unwrap();
    assert_eq!(
        read(),
        json!({"finished_at":"2026-10-19T09:00:00+00:00","result":"blocked","commits":{"repo":old}})
    );
    let next = commit(&repo, Some(&first));
    commit(&repo, Some(&next));
    let stderr = run("2026-10-20T10:30+00:00");
    assert!(
        stderr.contains("last careerbrew checkup: Mon Oct 19 09:00 (blocked)"),
        "{stderr}"
    );
    assert!(stderr.contains(&format!("repo at {old}: 2 commit(s) since")));
    assert_eq!(read()["finished_at"], "2026-10-20T10:30:00+00:00");
    assert!(!root.join("home/.local/state").exists());
}

#[test]
fn a_plugin_has_its_own_record_and_bad_requests_write_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("state/checkups");
    for (name, result) in [("../x", "green"), ("careerbrew", "ok")] {
        let out = isolated(root, BIN)
            .args(["record", name, result])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(!root.join("state").exists());
    }
    let invoke = |args: &[&str]| {
        let out = isolated(root, BIN)
            .env("TZ", "Asia/Tokyo")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(invoke(&["record", "demo-plugin", "degraded"]).is_empty());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert!(dir.join("demo-plugin.json").is_file());
    assert_eq!(
        invoke(&["last", "demo-plugin"]),
        "last demo-plugin checkup: Mon Oct 19 18:00 (degraded)\n"
    );
    assert!(invoke(&["record", "careerbrew", "green"]).is_empty());
    let row: Value =
        serde_json::from_slice(&fs::read(dir.join("careerbrew.json")).unwrap()).unwrap();
    assert_eq!(row["result"], "green");
    assert_eq!(row["commits"], json!({}));
    assert!(invoke(&["last", "demo-plugin"]).contains("(degraded)"));
    assert!(!root.join("home/.local/state").exists());
}

#[test]
fn invalid_lookups_report_no_history_without_touching_state() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["../x", "Bad_Name"] {
        let out = isolated(dir.path(), BIN)
            .args(["last", name])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{name}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("no earlier {name} checkup on this machine\n")
        );
        assert!(out.stderr.is_empty());
        assert!(!dir.path().join("state").exists());
    }
}

#[test]
fn unicode_checkout_names_keep_the_python_json_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Pin the spelling Git returns. Some filesystems decompose the accent.
    stub(
        root,
        "git",
        r#"case "$*" in
        *--short*) echo abc1234 ;;
        *--show-toplevel*) echo '/synthetic/café-🧪' ;;
        *) exit 1 ;;
    esac"#,
    );
    let out = isolated(root, BIN)
        .args(["record", "demo", "green", "."])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let file = root.join("state/checkups/demo.json");
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        r#"{
  "commits": {
    "caf\u00e9-\ud83e\uddea": "abc1234"
  },
  "finished_at": "2026-10-19T09:00:00+00:00",
  "result": "green"
}
"#
    );
}

/// Issue #1986: a plugin runs the built program from its own folder, with no
/// home set and only git on PATH (no Python, no cargo).
#[test]
fn the_built_program_works_from_any_folder_without_python_or_cargo() {
    // Inside the build folder, so that a hard link to the program is possible.
    let tmp = tempfile::tempdir_in(Path::new(BIN).parent().unwrap()).unwrap();
    let root = tmp.path();
    for folder in ["co/config", "co/target/release", "plugin", "path"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    // The two files that make a folder a checkout.
    for file in ["co/Cargo.toml", "co/config/native-routes.txt"] {
        fs::write(root.join(file), "").unwrap();
    }
    let program = root.join("co/target/release/careerbrew-native");
    fs::hard_link(env!("CARGO_BIN_EXE_careerbrew-native"), &program).unwrap();
    let real_git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|folder| folder.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    std::os::unix::fs::symlink(real_git, root.join("path/git")).unwrap();
    // The fixed clock works in a marked test home only (#1577). With no data
    // folder named, the program takes `private` of its own checkout.
    careerbrew_vault::test_home::marked(root.join("co/private"));
    // The build folder is inside this checkout: git must not find it.
    let ceiling = root.canonicalize().unwrap();
    let call = |args: &[&str]| {
        Command::new(&program)
            .arg("checkup-runs")
            .args(args)
            .env_clear()
            .env("HOME", root.join("home"))
            .env("PATH", root.join("path"))
            .env("GIT_CEILING_DIRECTORIES", &ceiling)
            .env("XDG_STATE_HOME", root.join("state"))
            .env("CAREERBREW_NOW", FIRST)
            .env("TZ", "UTC")
            .current_dir(root.join("plugin"))
            .output()
            .unwrap()
    };
    let invoke = |args: &[&str]| {
        let out = call(args);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };

    // With no repo argument, the run records the folder of the caller.
    let plugin = root.join("plugin");
    git(&plugin, &["init", "-q"]);
    let first = commit(&plugin, None);
    let head = git(&plugin, &["rev-parse", "--short", "HEAD"]);

    assert!(invoke(&["record", "acme", "green"]).is_empty());
    let record = fs::read(root.join("state/checkups/acme.json")).unwrap();
    let record: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(record["commits"], json!({"plugin": head}));

    commit(&plugin, Some(&first));
    let now = git(&plugin, &["rev-parse", "--short", "HEAD"]);
    assert_eq!(
        invoke(&["last", "acme"]),
        format!(
            "last acme checkup: Mon Oct 19 09:00 (green)\n  plugin at {head}: 1 commit(s) since, now at {now}\n"
        )
    );

    // A relative repo path is read from the caller's folder.
    let nested = plugin.join("nested");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "-q"]);
    commit(&nested, None);
    let inner = git(&nested, &["rev-parse", "--short", "HEAD"]);
    assert!(invoke(&["record", "acme", "green", "nested"]).is_empty());
    let record = fs::read(root.join("state/checkups/acme.json")).unwrap();
    let record: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(record["commits"], json!({"nested": inner}));
    let path = nested.canonicalize().unwrap();
    let last = invoke(&["last", "acme", path.to_str().unwrap()]);
    assert!(last.contains(&format!(
        "nested at {inner}: 0 commit(s) since, now at {inner}"
    )));

    // The old launcher collapsed ".." without visiting the missing folder.
    let relative = "scratch/../nested";
    assert!(!plugin.join("scratch").exists());
    let saved = root.join("state/checkups/demo.json");
    let legacy = json!({"commits":{"nested":inner},"finished_at":FIRST,"result":"degraded"});
    let bytes = serde_json::to_vec_pretty(&legacy).unwrap();
    fs::write(&saved, &bytes).unwrap();
    assert_eq!(
        invoke(&["last", "demo", relative]),
        format!("last demo checkup: Mon Oct 19 09:00 (degraded)\n  nested at {inner}: 0 commit(s) since, now at {inner}\n")
    );
    assert_eq!(fs::read(&saved).unwrap(), bytes);

    // A plugin can retain its history name and pass several checkouts.
    for result in ["green", "degraded", "blocked"] {
        assert!(invoke(&["record", "demo", result, ".", relative]).is_empty());
        let row: Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
        assert_eq!(row["commits"], json!({"plugin":now,"nested":inner}));
        let last = invoke(&["last", "demo", ".", relative]);
        assert!(last.contains(&format!("({result})")), "{last}");
        for (name, sha) in [("plugin", &now), ("nested", &inner)] {
            assert!(
                last.contains(&format!("{name} at {sha}: 0 commit(s) since")),
                "{last}"
            );
        }
    }

    // The plugin gets the program's own exit codes.
    let unknown = call(&["nope", "acme"]);
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");
    assert!(String::from_utf8_lossy(&unknown.stderr).starts_with("usage: checkup-runs"));
    assert_eq!(call(&["record", "acme", "ok"]).status.code(), Some(1));
}

// Intentional difference from Python: keep earlier rows and reject damaged history.
fn native(root: &Path) -> Command {
    let mut cmd = isolated(root, env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.env("PATH", "").arg("checkup-runs");
    cmd
}

#[test]
fn concurrent_native_records_keep_both_results_and_the_legacy_row() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("state/checkups");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("demo.json");
    let legacy = json!({"finished_at":FIRST,"result":"green","commits":{}});
    fs::write(&file, legacy.to_string()).unwrap();
    let start = |result: &str| {
        native(root)
            .args(["record", "demo", result])
            .spawn()
            .unwrap()
    };
    let mut a = start("blocked");
    let mut b = start("degraded");
    assert!(a.wait().unwrap().success());
    assert!(b.wait().unwrap().success());
    let row: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let earlier = row["previous"].as_array().unwrap();
    assert_eq!(earlier.len(), 2);
    assert_eq!(earlier[0], legacy);
    let mut results = [
        earlier[1]["result"].as_str().unwrap(),
        row["result"].as_str().unwrap(),
    ];
    results.sort();
    assert_eq!(results, ["blocked", "degraded"]);
    let last = native(root).args(["last", "demo"]).output().unwrap();
    assert!(last.status.success(), "{last:?}");
    assert!(String::from_utf8_lossy(&last.stdout).contains(row["result"].as_str().unwrap()));
}

#[test]
fn damaged_history_fails_closed_for_reads_and_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("state/checkups");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("demo.json");
    for bad in [
        "{",
        "{}",
        "null",
        r#"{"finished_at":"2026-10-19T09:00+00:00","result":"green","commits":{},"previous":[{}]}"#,
        r#"{"finished_at":"2026-10-19T09:00+00:00","result":"green","commits":{"demo":"?"}}"#,
    ] {
        fs::write(&file, bad).unwrap();
        for args in [&["last", "demo"][..], &["record", "demo", "green"]] {
            let out = native(root).args(args).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("damaged checkup history"));
            assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        }
    }
}
