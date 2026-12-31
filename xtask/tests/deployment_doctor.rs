#[path = "support/oracle.rs"]
mod oracle;
#[path = "support/report_renderer.rs"]
mod report_renderer;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn compare(home: &Path, mode: &str, ok: bool) {
    let run = |cmd: &mut Command| {
        let path = if mode == "runtime" {
            home.join("bin")
        } else {
            "/usr/bin:/bin".into()
        };
        let result = cmd
            .env_clear()
            .env("HOME", home)
            .env("PATH", path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(home)
            .output()
            .unwrap();
        assert!(![&result.stdout, &result.stderr]
            .iter()
            .any(|s| String::from_utf8_lossy(s).contains("canary")));
        result
    };
    let reference = oracle::expected("deployment-doctor", home);
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_deployment-doctor"));
    cmd.args([mode, "state"]);
    if mode == "command" {
        cmd.args(["manifest", "commands/example.md"]);
    }
    let actual = run(&mut cmd);
    let recorded = String::from_utf8(reference.stdout.clone()).unwrap();
    // Intentional Python difference (#23): a known login prompt is advice.
    if mode == "runtime" && recorded.contains("local auth: needs login") {
        assert!(actual.status.success());
        assert_eq!(
            actual.stdout,
            recorded.replace("FAIL  ", "warn  ").as_bytes()
        );
        assert_eq!(actual.stderr, reference.stderr);
    } else {
        assert_eq!(actual, reference);
    }
}

#[test]
fn bounded_runtime_responses() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    write(home, "state", "{}");
    compare(home, "runtime", true);
    for (agent, binary) in [("claude-code", "claude"), ("codex", "codex")] {
        let config = |enabled| {
            write(
                home,
                "state",
                &json!({"agents":[{"name":agent,"detected":enabled}]}).to_string(),
            )
        };
        config(true);
        compare(home, "runtime", false);
        let file = format!("bin/{binary}");
        for (reply, ok) in [
            ("echo '{\"loggedIn\":true}'", true),
            (
                "echo '{\"loggedIn\":false}'; echo 'Not logged in' >&2; exit 1",
                false,
            ),
            ("echo unavailable; exit 2", false),
            ("exec /bin/sleep 5", false),
        ] {
            let expected = if binary == "claude" {
                "auth status --json"
            } else {
                "login status"
            };
            write(home,&file,&format!("#!/bin/sh\necho called >> calls\n[ \"$*\" = '{expected}' ] || exit 3\necho canary >&2\n{reply}\n"));
            fs::set_permissions(home.join(&file), fs::Permissions::from_mode(0o755)).unwrap();
            compare(home, "runtime", ok);
            assert_eq!(fs::read_to_string(home.join("calls")).unwrap(), "called\n");
            fs::remove_file(home.join("calls")).unwrap();
        }
        write(home, &file, "#!/unavailable/interpreter\n");
        compare(home, "runtime", false);
        write(home, &file, "#!/bin/sh\necho called >> calls\nexit 1\n");
        fs::create_dir_all(home.join(if binary == "claude" {
            ".claude"
        } else {
            ".codex"
        }))
        .unwrap();
        config(false);
        compare(home, "runtime", true);
        assert!(!home.join("calls").exists());
        fs::remove_file(home.join(file)).unwrap();
        fs::remove_dir(home.join(if binary == "claude" {
            ".claude"
        } else {
            ".codex"
        }))
        .unwrap();
    }
}

#[test]
fn copies_and_bridge() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let dir = &home;
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .env_clear()
            .env("HOME", dir)
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(dir)
            .args(args)
            .status()
            .unwrap()
            .success())
    };
    git(&["init", "-q", "-b", "main"]);
    let state = |codex| {
        write(dir,"state",&json!({"commandSourceDirs":[{"path":dir.join("commands")}],"agents":[{"name":"codex","detected":codex}]}).to_string())
    };
    state(false);
    write(
        dir,
        "Agentfile.yaml",
        "commands: [./commands]\nskillDirectories: []\n",
    );
    let source = "---\ndescription: Demo\nallowed-tools: Bash\n---\nBody\n";
    let copy = "agent/commands/example.md";
    write(dir, "commands/example.md", source);
    compare(dir, "command", true);
    let mut hashes = json!({});
    let deploy = |map: &mut Value, path: &str, data: &str| {
        write(dir, path, data);
        map[dir.join(path).to_str().unwrap()] =
            json!(format!("{:x}", Sha256::digest(data.as_bytes())));
        write(dir, "manifest", &json!({"hashes":map}).to_string());
    };
    deploy(&mut hashes, copy, source);
    compare(dir, "command", true);
    write(dir, copy, "edited");
    compare(dir, "command", false);
    deploy(&mut hashes, copy, "older");
    compare(dir, "command", false);
    fs::remove_file(dir.join(copy)).unwrap();
    compare(dir, "command", false);
    deploy(&mut hashes, copy, source);
    state(true);
    compare(dir, "command", false);
    let prompt = ".codex/prompts/example.md";
    deploy(&mut hashes, prompt, "---\ndescription: Demo\n---\nBody\n");
    let bridge = ".codex/skills/agentbrew-command-example";
    let policy = format!("{bridge}/agents/openai.yaml");
    deploy(
        &mut hashes,
        &format!("{bridge}/references/command.md"),
        source,
    );
    deploy(
        &mut hashes,
        &format!("{bridge}/SKILL.md"),
        "references/command.md. Keep the current approval rules. Do not use shell expansion.",
    );
    deploy(
        &mut hashes,
        &policy,
        "policy: {allow_implicit_invocation: false}\n",
    );
    compare(dir, "command", true);
    deploy(&mut hashes, &format!("{bridge}/SKILL.md"), "unsafe wrapper");
    compare(dir, "command", false);
    deploy(
        &mut hashes,
        &format!("{bridge}/SKILL.md"),
        "references/command.md. Keep the current approval rules. Do not use shell expansion.",
    );
    write(dir, prompt, "stale");
    compare(dir, "command", false);
    deploy(&mut hashes, prompt, "---\ndescription: Demo\n---\nBody\n");
    compare(dir, "command", true);
    deploy(
        &mut hashes,
        &policy,
        "policy: {allow_implicit_invocation: true}\n",
    );
    compare(dir, "command", false);
    assert_eq!(
        fs::read_to_string(dir.join(&policy)).unwrap(),
        "policy: {allow_implicit_invocation: true}\n"
    );
}

fn isolated(home: &Path, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear()
        .env("HOME", home)
        .env("PATH", format!("{}/bin:/usr/bin:/bin", home.display()))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(home);
    cmd
}

fn git(home: &Path, args: &[&str]) {
    let out = isolated(home, "git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

fn checkout() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    git(&home, &["init", "-q", "-b", "main", "repo"]);
    write(&home, "repo/commands/example.md", "Body\n");
    git(&home, &["-C", "repo", "add", "commands/example.md"]);
    git(&home, &["-C", "repo", "commit", "-qm", "initial"]);
    git(
        &home,
        &[
            "-C",
            "repo",
            "update-ref",
            "refs/remotes/origin/main",
            "HEAD",
        ],
    );
    write(
        &home,
        "state",
        &json!({"commandSourceDirs":[{"path":home.join("repo/commands")}]}).to_string(),
    );
    for name in ["claude", "codex"] {
        let path = format!("bin/{name}");
        write(
            &home,
            &path,
            "#!/bin/sh\necho '{\"loggedIn\":true}'\necho canary >&2\n",
        );
        fs::set_permissions(home.join(path), fs::Permissions::from_mode(0o755)).unwrap()
    }
    deploy(&home, "client/commands/example.md", "Body\n");
    dir
}

fn deploy(home: &Path, path: &str, body: &str) {
    let mut manifest: Value = fs::read(home.join("manifest"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({"hashes":{}}));
    write(home, path, body);
    manifest["hashes"][home.join(path).to_str().unwrap()] =
        json!(format!("{:x}", Sha256::digest(body.as_bytes())));
    write(home, "manifest", &manifest.to_string());
}

fn check(home: &Path, repo: &str, failures: usize, expected: &str) -> String {
    let result = isolated(home, env!("CARGO_BIN_EXE_deployment-doctor"))
        .args(["check", "state", "manifest", repo])
        .output()
        .unwrap();
    let reference = oracle::expected("deployment-doctor", home);
    assert_eq!(result, reference);
    assert_eq!(
        result.status.code(),
        Some(i32::from(failures > 0)),
        "{result:?}"
    );
    let text = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        text.lines().filter(|s| s.starts_with("FAIL  ")).count(),
        failures,
        "{text}"
    );
    assert!(
        text.contains(expected) && !text.contains("canary"),
        "{text}"
    );
    text
}

#[test]
fn checkout_copies_and_checkup_fix() {
    let dir = checkout();
    let home = &dir.path().canonicalize().unwrap();
    deploy(home, "other/commands/example.md", "Body\n");
    check(home, "repo", 0, "2 copies");
    write(home, "other/commands/example.md", "owner edits");
    check(home,"repo",1,"edited by hand, so agentbrew sync skips it: ~/other/commands/example.md -> fix: agentbrew status --verbose");
    deploy(home, "other/commands/example.md", "old");
    let text = check(
        home,
        "repo",
        1,
        "(older than its source) -> fix: agentbrew sync",
    );
    for (ext, body) in [
        ("title", "Health"),
        ("cmd", "scripts/doctor.sh"),
        ("log", &text),
        ("rc", "1"),
    ] {
        write(home, &format!("logs/01-health.{ext}"), body);
    }
    let data = home.join("data");
    let page = isolated(home, report_renderer::binary())
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_EVENTS", "off")
        .args([
            "__report-html",
            "html",
            "careerbrew checkup",
            "logs",
            "out/page.html",
            "1",
        ])
        .output()
        .unwrap();
    assert!(page.status.success(), "{page:?}");
    let latest = fs::read(data.join("out/reports/latest.json")).unwrap();
    let report: Value = serde_json::from_slice(&latest).unwrap();
    let blockers = report["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1);
    assert_eq!(blockers[0]["command"], "agentbrew sync");
    fs::remove_file(home.join("other/commands/example.md")).unwrap();
    check(home, "repo", 1, "(missing) -> fix: agentbrew sync");
    fs::remove_dir(home.join("other/commands")).unwrap();
    check(home, "repo", 1, "(missing) -> fix: agentbrew sync");
    fs::remove_dir(home.join("other")).unwrap();
    check(home, "repo", 0, "1 copies");
}

#[test]
fn main_drift_and_linked_worktrees() {
    let dir = checkout();
    let home = &dir.path().canonicalize().unwrap();
    let run = |args: &[&str]| git(&home.join("repo"), args);
    run(&["worktree", "add", "-q", "-b", "topic", "../linked"]);
    write(home, "linked/commands/example.md", "linked");
    check(home, "linked", 0, "deployed and current");
    write(home, "repo/commands/example.md", "new");
    run(&["commit", "-qam", "local change"]);
    deploy(home, "client/commands/example.md", "new");
    check(home, "repo", 0, "deployed and current");
    write(home, "repo/commands/old.md", "old");
    run(&["add", "commands/old.md"]);
    run(&["commit", "-qm", "add"]);
    run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    run(&["rm", "-q", "commands/old.md"]);
    run(&["commit", "-qm", "remove"]);
    check(home, "repo", 0, "deployed and current");
    run(&["switch", "-qc", "upstream"]);
    write(home, "repo/commands/example.md", "newer");
    run(&["commit", "-qam", "update"]);
    run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    run(&["switch", "-q", "main"]);
    check(
        home,
        "repo",
        1,
        "behind origin/main -> fix: git -C ~/repo pull --ff-only && agentbrew sync",
    );
    run(&["switch", "-q", "upstream"]);
    write(home, "repo/commands/added.md", "added");
    run(&["add", "commands/added.md"]);
    run(&["commit", "-qm", "new command"]);
    run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    run(&["switch", "-q", "main"]);
    check(home, "repo", 2, "/added is on origin/main");
    run(&["switch", "-qc", "feat/demo"]);
    write(home, "repo/commands/example.md", "topic changes");
    deploy(home, "client/commands/example.md", "topic changes");
    check(home, "repo", 0, "commands deploy from branch feat/demo");
}

#[test]
fn invalid_metadata_and_unregistered_clients() {
    let dir = checkout();
    let home = &dir.path().canonicalize().unwrap();
    for body in ["[]", "\"x\"", "{\"hashes\":[]}", "{"] {
        write(home, "manifest", body);
        check(home, "repo", 0, "no agentbrew manifest");
    }
    write(home, "manifest", "{\"hashes\":{}}");
    for body in ["[]", "commandSourceDirs: 3", ": : :", "{}"] {
        write(home, "state", body);
        check(home, "repo", 0, "not deployed by agentbrew");
    }
    for client in [".claude", ".codex"] {
        fs::create_dir(home.join(client)).unwrap();
        fs::remove_file(home.join("state")).unwrap();
        fs::remove_file(home.join("manifest")).unwrap();
        assert!(!check(home, "repo", 3, "required agent command manifest").contains("optional"));
        write(home, "state", "commandSourceDirs: []");
        write(home, "manifest", "{\"hashes\":{}}");
        assert!(!check(home, "repo", 2, "not registered").contains("optional"));
        fs::remove_dir(home.join(client)).unwrap();
    }
}

fn copy_entry(home: &Path, agent: &str, name: &str) {
    if agent == "claude-code" {
        deploy(home, &format!("configured/commands/{name}.md"), "selected");
    } else {
        let root = format!("configured/skills/agentbrew-command-{name}");
        for (path,body) in [
            ("references/command.md","selected"),
            ("SKILL.md","references/command.md. Keep the current approval rules. Do not use shell expansion."),
            ("agents/openai.yaml","policy: {allow_implicit_invocation: false}"),
        ] {
            deploy(home,&format!("{root}/{path}"),body)
        }
    }
}

#[test]
fn custom_sources_require_commands_skills_and_resources() {
    use std::os::unix::fs::symlink;
    for agent in ["claude-code", "codex"] {
        let dir = checkout();
        let home = &dir.path().canonicalize().unwrap();
        let source = home.join("repo/nested/entrypoints/selected.md");
        write(home, "repo/nested/entrypoints/selected.md", "selected");
        symlink("selected.md", source.with_file_name("alias.md")).unwrap();
        write(
            home,
            "state",
            &json!({"agents":[{"name":agent,"detected":true,"skillsDir":"~/configured/skills"}],
            "commandSourceDirs":[{"path":source,"agentfile":home.join("repo")}]})
            .to_string(),
        );
        let config = |path: &str| {
            write(
                home,
                "repo/Agentfile.yaml",
                &json!({"commands":[path],"skillDirectories":["published"]}).to_string(),
            )
        };
        let skill = "published/example";
        write(home, &format!("repo/{skill}/SKILL.md"), "skill");
        write(home, &format!("repo/{skill}/resources/notes"), "notes");
        config("nested/entrypoints/selected.md");
        check(home, "repo", 2, "/selected");
        copy_entry(home, agent, "selected");
        check(home, "repo", 1, "skill example missing or stale");
        let target = home.join("configured/skills/example");
        write(&target, "SKILL.md", "skill");
        check(home, "repo", 1, "skill example missing or stale");
        write(&target, "resources/notes", "notes");
        write(&target, "owner", "extra");
        check(home, "repo", 0, "signed in");
        copy_entry(home, agent, "alias");
        config("nested/entrypoints");
        check(home, "repo", 0, "signed in");
        config("nested/entrypoints/../entrypoints/alias.md");
        check(home, "repo", 0, "signed in");
        fs::remove_dir_all(&target).unwrap();
        symlink(home.join("repo").join(skill), &target).unwrap();
        check(home, "repo", 0, "signed in");
        fs::remove_file(&target).unwrap();
        check(home, "repo", 1, "skill example missing or stale");
        if agent == "codex" {
            fs::create_dir_all(home.join(".agents/skills")).unwrap();
            symlink(
                home.join("repo").join(skill),
                home.join(".agents/skills/example"),
            )
            .unwrap();
            check(home, "repo", 0, "signed in");
        }
    }
}

#[test]
fn excluded_client_and_outside_source_alias() {
    let dir = checkout();
    let home = &dir.path().canonicalize().unwrap();
    write(home,"state",&json!({"agents":[{"name":"claude-code","detected":true,"skillsDir":"~/client/skills"},{"name":"codex","detected":false}],
        "commandSourceDirs":[{"path":home.join("repo/commands")}]}).to_string());
    deploy(
        home,
        ".codex/skills/agentbrew-command-example/references/command.md",
        "old",
    );
    check(home, "repo", 0, "1 copies");
    std::os::unix::fs::symlink(home.join("repo/commands"), home.join("outside")).unwrap();
    write(
        home,
        "repo/Agentfile.yaml",
        &json!({"commands":[home.join("outside/example.md")]}).to_string(),
    );
    // A read through the alias would update this old access time on atime/relatime mounts.
    let selected = home.join("repo/commands/example.md");
    let accessed = std::time::UNIX_EPOCH + std::time::Duration::from_secs(100);
    fs::File::open(&selected)
        .unwrap()
        .set_times(fs::FileTimes::new().set_accessed(accessed))
        .unwrap();
    let text = check(home, "repo", 1, "outside its owning checkout");
    assert_eq!(
        fs::metadata(&selected).unwrap().accessed().unwrap(),
        accessed
    );
    assert!(!text.contains("/example"));
}

#[test]
fn shell_rejects_crashes_and_counts_each_failure() {
    let source = include_str!("../../scripts/doctor.sh");
    let runner = source
        .split_once("# Begin Cargo probe.")
        .unwrap()
        .1
        .split_once("# End Cargo probe.")
        .unwrap()
        .0;
    let block = source
        .split_once("# A deployed /careerbrew-* command")
        .unwrap()
        .1
        .split_once('\n')
        .unwrap()
        .1
        .split_once("# End deployed commands check.")
        .unwrap()
        .0;
    let script = format!(
        r#"set -uo pipefail
fails=0
ok() {{ echo "ok    $1"; }}
fail() {{ echo "FAIL  $1 -> fix: $2"; fails=$((fails + 1)); }}
rust_ready=1
RUST_READY_BIN="$HOME/bin"
{runner}
{block}
exit "$fails""#
    );
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let run = || {
        isolated(home, "/bin/bash")
            .args(["-c", &script])
            .output()
            .unwrap()
    };
    let empty = run();
    assert!(empty.status.success());
    assert_eq!(String::from_utf8(empty.stdout).unwrap().lines().count(), 3);
    fs::create_dir(home.join(".claude")).unwrap();
    let missing = run();
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8(missing.stdout)
        .unwrap()
        .contains("crashed"));
    for (body, failures, crashed) in [
        ("echo canary >&2; exit 1", 1, true),
        ("echo 'ok    earlier'; exit 1", 1, true),
        ("echo 'ok    earlier'; exit 2", 1, true),
        ("echo canary; exit 0", 1, true),
        ("echo 'ok    a'; echo 'FAIL  b -> fix: c'; exit 1", 1, false),
        (
            "echo 'FAIL  b -> fix: c'; echo 'FAIL  d -> fix: e'; exit 1",
            2,
            false,
        ),
        ("echo 'ok    good'", 0, false),
    ] {
        write(
            home,
            "bin/cargo",
            &format!(
                r#"#!/bin/sh
[ "$RUSTUP_AUTO_INSTALL" = 0 ] && [ "$*" = "run --quiet --locked --offline -p careerbrew-xtask --bin deployment-doctor -- check $HOME/.config/agentbrew/state.yaml $HOME/.config/agentbrew/manifest.json ." ] || exit 99
{body}
"#
            ),
        );
        fs::set_permissions(home.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
        let out = run();
        assert_eq!(out.status.code(), Some(failures), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains("canary") && out.stderr.is_empty(), "{text}");
        assert_eq!(
            text.contains("deployed commands check crashed"),
            crashed,
            "{text}"
        );
        if !crashed && failures > 0 {
            assert!(text.contains("FAIL  b -> fix: c"))
        }
    }
}
