//! Two local revisions. No part of the checkout points to the build tree.
use super::*;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const PROGRAM: &str = "target/release/careerbrew-native";

fn fixture() -> (Home, PathBuf) {
    versions(1)
}

fn versions(level: u8) -> (Home, PathBuf) {
    strict(NOW);
    let mut h = start_home("work-version", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    restore(&h);
    let top = h._dir.path().join("installed");
    let origin = h._dir.path().join("origin");
    let git = |root: &std::path::Path, args: &[&str]| {
        let done = Command::new("git")
            .current_dir(root)
            .env_clear()
            .env("HOME", &h.home)
            .env("PATH", "/usr/bin:/bin")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?} {done:?}");
    };
    for dir in ["commands", "skills/example", "scripts", "config"] {
        fs::create_dir_all(origin.join(dir)).unwrap();
    }
    git(&origin, &["init", "-b", "main"]);
    for (path, body) in [
        (".gitignore", "target/\n"),
        (
            "Agentfile.yaml",
            "commands: [./commands]\nskills: [./skills]\n",
        ),
        ("commands/careerbrew.md", "test"),
        ("commands/work.md", "--loaded-stamp test:KEY"),
        ("config/work-records.json", r#"{"work update":1}"#),
        ("pyproject.toml", "[project]\nname = \"example\"\n"),
        ("scripts/native-program.sh", "test"),
        ("scripts/build-native.sh", "test"),
    ] {
        fs::write(origin.join(path), body).unwrap();
    }
    for version in ["old", "new"] {
        fs::write(origin.join("skills/example/SKILL.md"), version).unwrap();
        fs::write(
            origin.join("binary"),
            format!("#!/bin/sh\necho {version} --take-next-version\n"),
        )
        .unwrap();
        if version == "new" {
            fs::write(
                origin.join("config/work-records.json"),
                serde_json::json!({"work update":level}).to_string(),
            )
            .unwrap();
        }
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-m", version]);
        if version == "old" {
            git(h._dir.path(), &["clone", "origin", "installed"]);
            fs::create_dir_all(top.join("target/release")).unwrap();
            assert!(Command::new("/usr/bin/install")
                .current_dir(&top)
                .args(["-m", "755", "binary", PROGRAM])
                .status()
                .unwrap()
                .success());
        }
    }
    h.path = "/usr/bin:/bin".to_owned();
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", top.to_str().unwrap());
    fake_tools(
        &mut h,
        &[
            ("git", "exec /usr/bin/git \"$@\""),
            (
                "bash",
                r#"
case "$1" in
scripts/native-program.sh|scripts/build-native.sh)
  [ "$2" != --check ] || exit 1
  [ ! -f "$HOME/no-build" ] || exit 1
  /bin/mkdir -p target/release
  exec /usr/bin/install -m 755 binary target/release/careerbrew-native ;;
esac
exit 0"#,
            ),
            (
                "agentbrew",
                r#"
/bin/cp skills/example/SKILL.md "$HOME/deployed"
[ ! -f "$HOME/fail" ] || [ "$(/bin/cat "$HOME/deployed")" = new ]"#,
            ),
        ],
    );
    (h, top)
}

fn start(h: &Home, arg: &str) -> Command {
    let mut cmd = native_command(h, &["day", "start", arg]);
    cmd.current_dir(h._dir.path().join("installed"));
    if arg == "--update-only" {
        cmd.args(["--force", "--json", "--loaded-stamp", "test:fresh"]);
    }
    cmd
}

fn run(h: &Home, arg: &str, ok: bool) -> String {
    let out = start(h, arg).output().unwrap();
    assert_eq!(out.status.success(), ok, "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn installed(h: &Home, top: &std::path::Path, version: &str) {
    let out = Command::new(top.join(PROGRAM))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().starts_with(version));
    assert_eq!(
        fs::read_to_string(h.home.join("deployed")).unwrap(),
        version
    );
    assert_eq!(
        fs::read_to_string(top.join("skills/example/SKILL.md")).unwrap(),
        version
    );
}

fn trial(h: &Home) -> Value {
    let out = native_command(h, &["work", "measure", "--step", "8", "--json"])
        .current_dir(h._dir.path().join("installed"))
        .output()
        .unwrap();
    serde_json::from_slice::<Value>(&out.stdout).unwrap()["revert_tested"].clone()
}

#[test]
fn forced_start_holds_the_actual_program_until_explicit_release() {
    let (h, top) = fixture();
    assert!(run(&h, "--go-back", false).contains("No previous"));
    run(&h, "--update-only", true);
    installed(&h, &top, "new");
    let record = h.data.join("work/update-chat.json");
    let before = fs::read(&record).unwrap();
    run(&h, "--go-back", true);
    installed(&h, &top, "old");
    assert_eq!(fs::read(&record).unwrap(), before);
    let out = native_command(
        &h,
        &[
            "day",
            "start",
            "--update-only",
            "--force",
            "--json",
            "--loaded-stamp",
            "test:held",
        ],
    )
    .current_dir(&top)
    .output()
    .unwrap();
    assert!(out.status.success(), "{out:?}");
    let reply = String::from_utf8(out.stdout).unwrap();
    assert!(reply.contains("take the next version"), "{reply}");
    installed(&h, &top, "old");
    assert_eq!(trial(&h), "no data");
    run(&h, "--take-next-version", true);
    installed(&h, &top, "new");
    assert_eq!(trial(&h).as_f64(), Some(1.0));
}

#[test]
fn failed_sync_restores_the_program_and_deployment() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    fs::write(h.home.join("fail"), "").unwrap();
    run(&h, "--go-back", false);
    installed(&h, &top, "new");
    fs::write(top.join("binary"), "edit").unwrap();
    fs::write(top.join("keep"), "untracked").unwrap();
    assert!(run(&h, "--go-back", false).contains("edits"));
    assert_eq!(fs::read_to_string(top.join("keep")).unwrap(), "untracked");
    assert_eq!(fs::read_to_string(top.join("binary")).unwrap(), "edit");
}

#[test]
fn simultaneous_requests_have_one_winner() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    let mut first = start(&h, "--go-back").spawn().unwrap();
    let second = start(&h, "--go-back").status().unwrap();
    assert_ne!(first.wait().unwrap().success(), second.success());
    installed(&h, &top, "old");
}

#[test]
fn newer_work_record_format_refuses_without_changing_the_install() {
    let (h, top) = versions(2);
    run(&h, "--update-only", true);
    assert!(run(&h, "--go-back", false).contains("work update"));
    installed(&h, &top, "new");
}

#[test]
fn rebuild_uses_the_saved_commit_or_leaves_the_new_program() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    let cache = top.join("target/work-version");
    let state: Value =
        serde_json::from_slice(&fs::read(cache.join("state.json")).unwrap()).unwrap();
    let slot = cache.join(state["previous"]["slot"].as_str().unwrap());
    fs::remove_file(slot.join("program")).unwrap();
    fs::write(h.home.join("no-build"), "").unwrap();
    assert!(run(&h, "--go-back", false).contains("could not be built"));
    installed(&h, &top, "new");
    fs::remove_file(h.home.join("no-build")).unwrap();
    run(&h, "--go-back", true);
    installed(&h, &top, "old");
    run(&h, "--take-next-version", true);
    installed(&h, &top, "new");
    assert_eq!(trial(&h), "no data");
}

#[test]
fn replaced_program_does_not_count_as_a_held_start() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    let newer = fs::read(top.join(PROGRAM)).unwrap();
    run(&h, "--go-back", true);
    fs::write(top.join(PROGRAM), newer).unwrap();
    let reply = run(&h, "--update-only", false);
    assert!(reply.contains("Cannot verify"));
    assert_eq!(trial(&h), "no data");
}
