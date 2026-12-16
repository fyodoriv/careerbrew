use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn compare(home: &Path, mode: &str, ok: bool) {
    let probe = r#"
import sys,json,runpy
from pathlib import Path
from careerbrew.agent_workflows import agent_runtime_rows
if sys.argv[1]=='runtime':
    results=agent_runtime_rows(json.loads(Path('state').read_bytes()))
else:
    results=runpy.run_path(sys.argv[2])['rows'](Path.cwd(),Path('manifest'),Path('state'))
for ok, what, fix in results:
    print(f"ok    {what}" if ok else f"FAIL  {what} -> fix: {fix}")
sys.exit(0 if all(r[0] for r in results) else 1)
"#;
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
    let reference = run(Command::new(root().join(".venv/bin/python"))
        .args(["-c", probe, mode])
        .arg(root().join("scripts/check-deployed-commands.py")));
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_deployment-doctor"));
    cmd.args([mode, "state"]);
    if mode == "command" {
        cmd.args(["manifest", "commands/example.md"]);
    }
    assert_eq!(run(&mut cmd), reference);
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
            assert_eq!(
                fs::read_to_string(home.join("calls")).unwrap(),
                "called\ncalled\n"
            );
            fs::remove_file(home.join("calls")).unwrap();
        }
        config(false);
        compare(home, "runtime", true);
        assert!(!home.join("calls").exists());
        fs::remove_file(home.join(file)).unwrap();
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
    write(dir, prompt, "stale");
    compare(dir, "command", false);
    deploy(
        &mut hashes,
        &policy,
        "policy: {allow_implicit_invocation: true}\n",
    );
    compare(dir, "command", false);
    assert_eq!(fs::read_to_string(dir.join(prompt)).unwrap(), "stale");
}
