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
