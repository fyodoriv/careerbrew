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
    for dir in [
        "commands",
        "skills/careerbrew-work-day/parts/",
        "skills/example",
        "scripts",
        "config",
    ] {
        fs::create_dir_all(origin.join(dir)).unwrap();
    }
    git(&origin, &["init", "-b", "main"]);
    for (path, body) in [
        (".gitignore", "target/\n"),
        (
            "Agentfile.yaml",
            "commands: [./commands]\nskills: [./skills]\n",
        ),
        ("skills/careerbrew-work-day/parts/app.md", "test"),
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
            (
                "git",
                r#"
if [ "$3" = checkout ]; then
  /usr/bin/git "$@" || exit 1
  /bin/cp "$2/target/work-version/state.json" "$HOME/at-checkout"
  exit 0
fi
exec /usr/bin/git "$@""#,
            ),
            (
                "bash",
                r#"
case "$1" in
scripts/native-program.sh|scripts/build-native.sh)
  [ "$2" != --check ] || exit 1
  [ ! -f "$HOME/no-build" ] || exit 1
  /bin/mkdir -p target/release
  /usr/bin/install -m 755 binary target/release/careerbrew-native || exit 1
  if [ "$1" = scripts/build-native.sh ]; then echo '# rebuilt' >> target/release/careerbrew-native; fi ;;
esac
exit 0"#,
            ),
            (
                "agentbrew",
                r#"
/bin/cp skills/example/SKILL.md "$HOME/deployed"
[ ! -f "$HOME/always-fail" ] || exit 1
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
    assert!(run(&h, "--go-back", false).contains("Stay on the current version"));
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
    fs::write(h.home.join("fail"), "").unwrap();
    run(&h, "--go-back", false);
    installed(&h, &top, "new");
    fs::remove_file(h.home.join("fail")).unwrap();
    run(&h, "--go-back", true);
    installed(&h, &top, "old");
    run(&h, "--take-next-version", true);
    installed(&h, &top, "new");
    assert_eq!(trial(&h), "no data");
}

#[test]
fn held_start_repairs_a_replaced_program_and_release_does_not_need_it() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    let newer = fs::read(top.join(PROGRAM)).unwrap();
    run(&h, "--go-back", true);
    fs::write(top.join(PROGRAM), &newer).unwrap();
    run(&h, "--update-only", true);
    installed(&h, &top, "old");
    fs::write(top.join(PROGRAM), newer).unwrap();
    run(&h, "--take-next-version", true);
    installed(&h, &top, "new");
}

#[test]
fn failed_build_after_pull_keeps_the_pre_pull_installation() {
    let (h, top) = fixture();
    fs::write(h.home.join("no-build"), "").unwrap();
    assert!(run(&h, "--update-only", true).contains("native program"));
    assert_eq!(
        fs::read_to_string(top.join("skills/example/SKILL.md")).unwrap(),
        "new"
    );
    fs::write(top.join(PROGRAM), "#!/bin/sh\nexit 1\n").unwrap();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    installed(&h, &top, "old");
}

#[test]
fn interrupted_switch_resumes_in_both_directions() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    for (arg, version) in [("--go-back", "old"), ("--take-next-version", "new")] {
        let before = fs::read(top.join(PROGRAM)).unwrap();
        run(&h, arg, true);
        // Replay exactly the state at checkout without killing a process.
        fs::copy(
            h.home.join("at-checkout"),
            top.join("target/work-version/state.json"),
        )
        .unwrap();
        fs::write(top.join(PROGRAM), before).unwrap();
        fs::write(h.home.join("deployed"), "interrupted").unwrap();
        run(&h, "--update-only", true);
        installed(&h, &top, version);
    }
}

#[test]
fn release_with_a_plugin_without_a_tree_digest_does_not_hand_over() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    let plugin = h.data.join("plugins/sample");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: '1'\n",
    )
    .unwrap();
    fs::write(h.data.join("plugins.lock.json"),serde_json::json!({"plugins":{"sample":{
        "name":"sample","version":"1","origin":"plugin:sample","commands":[],"exec_allowed":false
    }}}).to_string()).unwrap();
    fs::remove_file(top.join(PROGRAM)).unwrap();
    run(&h, "--take-next-version", true);
    installed(&h, &top, "new");
}

#[test]
fn damaged_state_is_preserved_and_named_during_update() {
    let (h, top) = fixture();
    let cache = top.join("target/work-version");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("state.json"), "broken").unwrap();
    let reply = run(&h, "--update-only", true);
    assert!(reply.contains("target/work-version/state.json"), "{reply}");
    assert!(fs::read_dir(cache)
        .unwrap()
        .flatten()
        .any(|f| fs::read(f.path()).is_ok_and(|b| b == b"broken")));
    installed(&h, &top, "new");
}

fn branch_git(h: &Home, top: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new("/usr/bin/git")
        .current_dir(top)
        .env_clear()
        .env("HOME", &h.home)
        .env("PATH", "/usr/bin:/bin")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn undo_sync_failure_clears_the_goal_before_retrying() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    fs::write(h.home.join("always-fail"), "").unwrap();
    let reply = run(&h, "--go-back", false);
    assert!(
        reply.contains("The agent sync failed. Run `agentbrew sync`"),
        "{reply}"
    );
    assert_eq!(branch_git(&h, &top, &["branch", "--show-current"]), "main");
    let state: Value =
        serde_json::from_slice(&fs::read(top.join("target/work-version/state.json")).unwrap())
            .unwrap();
    assert_eq!(state["held"], false);
    assert!(state["goal"].is_null());
    let retry = run(&h, "--update-only", false);
    assert!(retry.contains("agent commands"), "{retry}");
    installed(&h, &top, "new");
}

#[test]
fn damage_and_edits_keep_the_evidence_until_safe() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    let path = top.join("target/work-version/state.json");
    fs::write(&path, "broken").unwrap();
    fs::write(top.join("skills/example/SKILL.md"), "local").unwrap();
    assert!(run(&h, "--update-only", false).contains("edits"));
    assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    fs::write(top.join("skills/example/SKILL.md"), "old").unwrap();
    run(&h, "--update-only", true);
    installed(&h, &top, "new");
}

#[test]
fn detached_without_a_cache_needs_an_explicit_release() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    fs::remove_dir_all(top.join("target/work-version")).unwrap();
    for edited in [false, true] {
        if edited {
            fs::write(top.join("binary"), "edit").unwrap();
        }
        let line = "The checkout is detached. Say take the next version to return to main.";
        assert!(plain_start(&h, &top).contains(line));
        let reply: Value = serde_json::from_str(&run(&h, "--update-only", false)).unwrap();
        assert_eq!(reply["refresh"][0]["status"], "detached");
        assert!(reply["warning"].as_str().unwrap().contains(line));
        if edited {
            assert_eq!(fs::read_to_string(top.join("binary")).unwrap(), "edit");
        }
    }
    fs::write(top.join("binary"), fs::read(top.join(PROGRAM)).unwrap()).unwrap();
    installed(&h, &top, "old");
    run(&h, "--take-next-version", true);
    installed(&h, &top, "new");
}

fn plain_start(h: &Home, top: &std::path::Path) -> String {
    let out = native_command(h, &["day", "start", "--json"])
        .current_dir(top)
        .env("CAREERBREW_NATIVE_REPO", top)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let row: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(row["preflight"].is_array(), "{row}");
    assert_eq!(row["refresh"][0]["status"], "detached");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn held_day_plan_survives_untracked_files_and_pending_switches() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    assert!(plain_start(&h, &top).contains("Holding careerbrew"));
    fs::write(top.join("keep"), "mine").unwrap();
    assert!(plain_start(&h, &top).contains("Holding careerbrew"));
    fs::copy(
        h.home.join("at-checkout"),
        top.join("target/work-version/state.json"),
    )
    .unwrap();
    assert!(plain_start(&h, &top).contains("finish the switch"));
    assert_eq!(fs::read_to_string(top.join("keep")).unwrap(), "mine");
    installed(&h, &top, "old");
}

#[test]
fn busy_main_leaves_the_linked_worktree_held_without_a_release_goal() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    let linked = h._dir.path().join("linked");
    branch_git(
        &h,
        &top,
        &[
            "worktree",
            "add",
            "--detach",
            linked.to_str().unwrap(),
            "HEAD",
        ],
    );
    copy_tree(&top.join("target"), &linked.join("target"));
    branch_git(&h, &top, &["switch", "main"]);
    let state = linked.join("target/work-version/state.json");
    let before = fs::read(&state).unwrap();
    let out = start(&h, "--take-next-version")
        .current_dir(&linked)
        .env("CAREERBREW_NATIVE_REPO", &linked)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Git cannot check out main here"),
        "{out:?}"
    );
    assert_eq!(fs::read(&state).unwrap(), before);
    plain_start(&h, &linked);
    installed(&h, &linked, "old");
}

#[test]
fn local_commit_needs_a_ref_before_leaving_the_hold() {
    let (h, top) = fixture();
    run(&h, "--update-only", true);
    run(&h, "--go-back", true);
    branch_git(&h, &top, &["commit", "--allow-empty", "-m", "local"]);
    let local = branch_git(&h, &top, &["rev-parse", "HEAD"]);
    for arg in ["--update-only", "--go-back", "--take-next-version"] {
        assert!(run(&h, arg, false).contains("git switch -c my-work"));
    }
    branch_git(&h, &top, &["switch", "-c", "my-work"]);
    run(&h, "--take-next-version", true);
    assert_eq!(branch_git(&h, &top, &["rev-parse", "my-work"]), local);
    installed(&h, &top, "new");
}

#[test]
fn unavailable_version_store_only_warns_on_an_ordinary_update() {
    const WARNING: &str =
        "No previous version saved. Check disk space and permissions of target/work-version.";
    for linked in [false, true] {
        let (h, top) = fixture();
        let cache = top.join("target/work-version");
        let outside = h._dir.path().join("outside");
        if linked {
            fs::create_dir(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, &cache).unwrap();
        } else {
            fs::write(cache, "unavailable").unwrap();
        }
        let reply = run(&h, "--update-only", true);
        assert_eq!(reply.matches(WARNING).count(), 1);
        assert!(!reply.contains("Version not switched"));
        assert!(!outside.join("state.json").exists());
        installed(&h, &top, "new");
    }
}
