#[path = "support/repository_gate.rs"]
mod repository_gate;
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn compare(repo: &Path, ok: bool) {
    let reference = Command::new(root().join(".venv/bin/python"))
        .current_dir(repo)
        .arg("scripts/check-stories.py")
        .env("PYTHONPATH", root().join("src"))
        .output()
        .unwrap();
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    if repo != root() {
        repository_gate::compare(repo, "stories", false, &reference);
    }
    let result = Command::new(env!("CARGO_BIN_EXE_check-stories"))
        .current_dir(repo)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&reference.stdout),
        "{:?}",
        result.stderr
    );
    assert_eq!(result.status, reference.status);
    assert_eq!(result.stderr, reference.stderr);
}

fn write(repo: &Path, file: &str, text: &str) {
    let path = repo.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text.replace("\\x60", "\x60")).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    write(
        repo,
        "scripts/check-stories.py",
        &fs::read_to_string(root().join("scripts/check-stories.py")).unwrap(),
    );
    write(repo, "web/src/router.ts", r#"label: "Today""#);
    write(repo, "config/goals.yaml", "metrics: {}");
    write(repo, "tests/e2e/us-01-example.sh", "");
    write(
        repo,
        "skills/careerbrew-example/SKILL.md",
        "<!-- careerbrew:dual-host-shared-memory -->\ncareerbrew where docs/agent-hosts.md",
    );
    write(
        repo,
        "docs/user-stories.md",
        r#"## US-01: Example
- **Mode**: platform
- **Host contract**: dual-host-shared-memory
- **As** a user, **I want** an example, **so that** it helps.
- **Acceptance criteria**:
  - Given one, when two, then three.
  - Given four, when five, then six.
- **Metric**: things. **Target**: 1.
- **Skill**: \x60skills/careerbrew-example\x60
- **Web views**: Today
| tests/e2e/us-01-example.sh |
"#,
    );
    dir
}

#[test]
fn tracked_stories() {
    compare(root(), true)
}

#[test]
fn approved_widths_named_and_dynamic() {
    let dir = fixture();
    let repo = dir.path();
    compare(repo, false);
    let spec = "web/visual/us-01-example.spec.ts";
    write(repo, spec, "await shot(page, 'plan');");
    compare(repo, false);
    for width in ["desktop", "phone"] {
        write(
            repo,
            &format!("web/visual/__screenshots__/us-01-example.spec.ts/plan-{width}-linux.png"),
            "synthetic",
        );
        compare(repo, width == "phone");
    }
    write(repo, spec, "await shot(page, name);");
    compare(repo, true);
    fs::remove_file(
        repo.join("web/visual/__screenshots__/us-01-example.spec.ts/plan-phone-linux.png"),
    )
    .unwrap();
    compare(repo, false);
    fs::remove_file(repo.join(spec)).unwrap();
    compare(repo, false);
}

#[test]
fn story_requirements_and_workflow_boundary() {
    let dir = fixture();
    let repo = dir.path();
    let story = "docs/user-stories.md";
    let text = fs::read_to_string(repo.join(story)).unwrap();
    for (value, ok) in [
        ("none", true),
        ("none (web app only)", true),
        ("none\nweb app", false),
        ("Missing", false),
    ] {
        write(repo, story, &text.replace("Today", value));
        compare(repo, ok);
    }
    write(repo, story, "## US-01: Example\n");
    compare(repo, false);
    write(repo, story, &text.replace("Today", "none"));
    fs::remove_file(repo.join("tests/e2e/us-01-example.sh")).unwrap();
    compare(repo, false);
    write(
        repo,
        "Agentfile.yaml",
        "commands: [./cmd.md]\nskillDirectories: []",
    );
    write(repo, "cmd.md", "AskUserQuestion");
    compare(repo, false);
    let other = tempfile::tempdir().unwrap();
    write(other.path(), "other.md", "unreachable");
    fs::remove_file(repo.join("cmd.md")).unwrap();
    symlink(other.path().join("other.md"), repo.join("cmd.md")).unwrap();
    compare(repo, false);
}
