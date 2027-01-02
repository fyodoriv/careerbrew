//! Only explicit reference comparisons and recording need the pinned interpreter.
use super::{base, repo, Command, Home, PathBuf, Scenario, Side, BIN};

const ORACLE_PIN: &str = include_str!("../../../../config/step-oracle-pin.txt");

/// The recorder already owns a pinned checkout. Live comparison tests use
/// its helpers too, without putting a Python module in the working tree.
fn oracle_helpers() -> PathBuf {
    if let Some(root) = std::env::var_os("CAREERBREW_STEP_RECORD_ROOT") {
        return PathBuf::from(root).canonicalize().unwrap();
    }
    static HELPERS: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    HELPERS
        .get_or_init(|| {
            let temp = tempfile::tempdir().unwrap();
            for file in [
                "tests/__init__.py",
                "tests/oracles/legacy_archive.py",
                "tests/oracles/model_guard/sitecustomize.py",
            ] {
                let output = Command::new("git")
                    .current_dir(repo())
                    .args(["show", &format!("{}:{file}", ORACLE_PIN.trim())])
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "missing pinned oracle helper {file}"
                );
                let path = temp.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, output.stdout).unwrap();
            }
            temp
        })
        .path()
        .to_owned()
}

/// During replay there is no interpreter, so the guard needs no checkout.
pub fn model_guard() -> String {
    if !repo().join(".venv/bin/python").is_file()
        && std::env::var_os("CAREERBREW_STEP_RECORD_ROOT").is_none()
    {
        return "/nonexistent/model-guard".to_owned();
    }
    let guard = oracle_helpers().join("tests/oracles/model_guard");
    assert!(
        guard.join("sitecustomize.py").is_file(),
        "missing pinned model guard"
    );
    guard.to_str().unwrap().to_owned()
}

pub fn python(home: &Home, args: &[&str]) -> Command {
    let mut cmd = setup_python(home);
    cmd.args(["-m", "careerbrew"]).args(args);
    if args.first() == Some(&"backup") {
        cmd.env("CAREERBREW_NATIVE_BIN", BIN);
    }
    cmd
}

/// Keep the interpreter, startup guard and import directory together.
pub fn setup_python(home: &Home) -> Command {
    let mut child = Command::new(repo().join(".venv/bin/python"));
    base(&mut child, home);
    child
}

pub fn legacy_archive(home: &Home) -> Command {
    let mut child = setup_python(home);
    let search = std::env::join_paths([PathBuf::from(model_guard()), oracle_helpers()]).unwrap();
    // -P makes the pinned package win over tests in the current directory.
    child.env("PYTHONPATH", search);
    child.args([
        "-P",
        "-c",
        "from tests.oracles.legacy_archive import create; print(create()[0])",
    ]);
    child
}

pub fn python_setup(home: &Home, scenario: &Scenario) {
    for args in scenario.cli {
        let mut child = if *args == ["backup", "create"] {
            legacy_archive(home)
        } else {
            python(home, args)
        };
        let done = child.env("CAREERBREW_NATIVE", "off").output().unwrap();
        assert!(
            done.status.success(),
            "{}: setup {args:?}: {done:?}",
            scenario.id
        );
    }
}

pub(super) fn reference(home: &Home, args: &[&str], side: &Side) -> Command {
    let mut cmd = python(home, args);
    if matches!(side, Side::Python) {
        cmd.env("CAREERBREW_NATIVE", "off");
    } else {
        cmd.env("CAREERBREW_NATIVE_BIN", &home.console_bin);
    }
    // The console script runs a forced or update-only start itself.
    let python_runs = matches!(side, Side::Python)
        || (args.starts_with(&["day", "start"])
            && args
                .iter()
                .any(|a| matches!(*a, "--update-only" | "--force")));
    // Each side expects its own checkout (`update_checkout`).
    let top = home.env.iter().find(|(key, _)| key == "PYTHON_TOP");
    if let Some((_, top)) = top.filter(|_| python_runs) {
        cmd.env("FAKE_TOP", top);
    }
    cmd
}
