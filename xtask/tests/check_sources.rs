#[path = "support/oracle.rs"]
mod oracle;
#[path = "support/repository_gate.rs"]
mod repository_gate;
use chrono::{Days, Local, NaiveDate};
use std::{fs, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

/// Run the native check. On a synthetic repo its output must equal what the
/// retired `scripts/check-sources.py` printed (`fixtures/oracle`), directly
/// and as the gate's `sources` step; on this repo it must pass.
fn compare(repo: &Path, extra: bool, ok: bool) {
    let native = Command::new(env!("CARGO_BIN_EXE_check-sources"))
        .env("CAREERBREW_EXTRA_KNOWLEDGE", if extra { "1" } else { "0" })
        .current_dir(repo)
        .output()
        .unwrap();
    assert_eq!(native.status.success(), ok, "{native:?}");
    if repo == root() {
        assert!(String::from_utf8_lossy(&native.stdout).contains("0 problem(s)"));
        return;
    }
    let mut reference = oracle::expected("check_sources", repo);
    // The importer is a Rust command now, so the advice names it.
    reference.stdout = String::from_utf8(reference.stdout)
        .unwrap()
        .replace("scripts/import-research.py", "cargo xtask import-research")
        .into_bytes();
    assert_eq!(native, reference);
    repository_gate::compare(repo, "sources", extra, &reference);
}

#[test]
fn base_sources() {
    compare(root(), false, true)
}

// The Python transcript records elapsed days. Move only the synthetic
// dates so that an incorrect age still breaks the byte comparison.
fn source_dates(today: NaiveDate) -> [NaiveDate; 2] {
    [today - Days::new(2175), today - Days::new(2481)]
}

#[test]
fn source_dates_preserve_the_recorded_ages_after_midnight() {
    let recorded = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    assert_eq!(
        source_dates(recorded).map(|d| d.to_string()),
        ["2021-01-01", "2020-03-01"]
    );
    assert_eq!(
        source_dates(recorded.succ_opt().unwrap()).map(|d| d.to_string()),
        ["2021-01-02", "2020-03-02"]
    );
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
    compare(repo, false, false);
    let [z, a] = source_dates(Local::now().date_naive());
    write(
        "knowledge/sources.yaml",
        &format!(
            "sources:\n  z: {{title: Example, url: 'https://example.org', checked: {z}}}\n  a: {{title: Second, url: 'https://example.org', checked: {a}}}\n"
        ),
    );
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

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The control of a retired `tests/unit/test_interview_prep.py` case: the
/// batch folder `knowledge/companies-extra` counts only with
/// `CAREERBREW_EXTRA_KNOWLEDGE=1`, and then its unsourced facts fail.
#[test]
fn the_batch_folder_counts_only_when_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    for folder in ["knowledge/interview", "knowledge/companies", "config"] {
        copy_tree(&root().join(folder), &repo.join(folder));
    }
    for name in ["sources.yaml", "strategy.yaml"] {
        fs::copy(
            root().join("knowledge").join(name),
            repo.join("knowledge").join(name),
        )
        .unwrap();
    }
    let extra = repo.join("knowledge/companies-extra");
    fs::create_dir_all(&extra).unwrap();
    fs::write(extra.join("bad.yaml"), "id: bad\nname: Bad Co\nexamplecity_presence: {value: true}\nloop:\n  - {step: behavioral, notes: n, sources: []}\nsources: []\n").unwrap();
    let run = |flag: &str| {
        Command::new(env!("CARGO_BIN_EXE_check-sources"))
            .env("CAREERBREW_EXTRA_KNOWLEDGE", flag)
            .current_dir(repo)
            .output()
            .unwrap()
    };
    let base = run("0");
    assert!(base.status.success(), "{base:?}");
    assert!(String::from_utf8(base.stdout)
        .unwrap()
        .contains("5 companies, 0 problem(s)"));
    let batch = run("1");
    assert_eq!(batch.status.code(), Some(1), "{batch:?}");
    let out = String::from_utf8(batch.stdout).unwrap();
    for line in [
        "6 companies",
        "company bad loop 1: no sources",
        "company bad examplecity_presence: no sources",
    ] {
        assert!(out.contains(line), "{line}: {out}");
    }
}
