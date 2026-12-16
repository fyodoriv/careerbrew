#[path = "support/repository_gate.rs"]
mod repository_gate;
use std::{fs, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn compare(repo: &Path, extra: bool, ok: bool) {
    let run = |native| {
        let mut cmd = if native {
            Command::new(env!("CARGO_BIN_EXE_check-sources"))
        } else {
            let mut cmd = Command::new(root().join(".venv/bin/python"));
            cmd.arg("scripts/check-sources.py");
            cmd
        };
        cmd.env("CAREERBREW_EXTRA_KNOWLEDGE", if extra { "1" } else { "0" })
            .current_dir(repo)
            .output()
            .unwrap()
    };
    let reference = run(false);
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    assert_eq!(run(true), reference);
    if repo != root() {
        repository_gate::compare(repo, "sources", extra, &reference);
    }
}

#[test]
fn base_sources() {
    compare(root(), false, true)
}

#[test]
fn optional_knowledge_and_negative_controls() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let write = |name: &str, data: &str| {
        let p = repo.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    };
    write(
        "scripts/check-sources.py",
        &fs::read_to_string(root().join("scripts/check-sources.py")).unwrap(),
    );
    compare(repo, false, false);
    write("knowledge/sources.yaml","sources:\n  z: {title: Example, url: 'https://example.org', checked: 2021-01-01}\n  a: {title: Second, url: 'https://example.org', checked: 2020-03-01}\n");
    write(
        "knowledge/strategy.yaml",
        "rules: [{id: rule, text: example, sources: [z]}]\n",
    );
    write("config/goals.yaml", "metrics: {demo: {sources: [a]}}\n");
    write("knowledge/interview/steps.yaml", "steps: {}");
    write(
        "knowledge/companies/example.yaml",
        "sources: [a]\nremote_policy: {sources: [z]}",
    );
    compare(repo, false, true);
    write(
        &["knowledge", "sources-extra.yaml"].join("/"),
        "sources:\n  z: {title: Example}\n  broken: {checked: yesterday}\n",
    );
    write(&["knowledge", "companies-extra", "second.yaml"].join("/"),"sources: [missing]\nlocal_presence: {}\nremote_policy: {}\nloop: [{step: missing}]\nai_policy: {sources: [bad]}\ncompany_tips: [{}]\n");
    compare(repo, false, true);
    compare(repo, true, false);
    write("knowledge/strategy.yaml", "rules: [{id: missing}]");
    write("config/goals.yaml", "metrics: {demo: {sources: [unknown]}}");
    write(
        "knowledge/interview/steps.yaml",
        "steps:\n  screen:\n    tips: [{sources: [unknown]}]\n    traps: [{}]\n",
    );
    compare(repo, false, false);
}

#[test]
fn gate_rechecks_ignored_knowledge_when_selection_or_content_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .args(args)
            .current_dir(repo)
            .status()
            .unwrap()
            .success());
    };
    git(&["init", "-q"]);
    fs::create_dir_all(repo.join("knowledge/interview")).unwrap();
    fs::create_dir_all(repo.join("config")).unwrap();
    let extra = ["knowledge", "sources-extra.yaml"].join("/");
    fs::write(repo.join(".gitignore"), format!(".metrics/\n{extra}\n")).unwrap();
    fs::write(repo.join("knowledge/sources.yaml"), "sources: {}").unwrap();
    fs::write(repo.join("knowledge/interview/steps.yaml"), "steps: {}").unwrap();
    fs::write(repo.join("knowledge/strategy.yaml"), "rules: []").unwrap();
    fs::write(repo.join("config/goals.yaml"), "metrics: {}").unwrap();
    git(&["add", "knowledge", "config", ".gitignore"]);
    let run = |extra: &str| {
        Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .args(["gate-steps", "fast"])
            .current_dir(repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("CAREERBREW_EXTRA_KNOWLEDGE", extra)
            .env("CHECK_STEPS", "sources")
            .output()
            .unwrap()
    };
    let invalid = "sources:\n  broken: {checked: yesterday}\n";
    fs::write(repo.join(&extra), invalid).unwrap();
    let first = run("0");
    assert!(first.status.success(), "{first:?}");
    assert!(String::from_utf8(run("0").stdout)
        .unwrap()
        .contains("sources cached"));
    let bad = run("1");
    assert!(!bad.status.success());
    assert!(String::from_utf8(bad.stdout).unwrap().contains("broken"));
    fs::write(repo.join(&extra), "sources: {}").unwrap();
    assert!(run("1").status.success());
    fs::write(repo.join(&extra), invalid).unwrap();
    assert!(!run("1").status.success());
}
