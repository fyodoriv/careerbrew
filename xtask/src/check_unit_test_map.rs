use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;
use std::process::{Command, ExitCode};

const MAP: &str = "docs/plans/unit-test-map.csv";

pub fn command() -> ExitCode {
    match check(Path::new(".")) {
        Ok(count) => {
            println!("check-unit-test-map: {count} files mapped");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("check-unit-test-map: {error}");
            ExitCode::FAILURE
        }
    }
}

fn check(root: &Path) -> Result<usize, Box<dyn Error>> {
    let files = indexed_python_files(root)?;
    let mut csv = csv::Reader::from_path(root.join(MAP))?;
    if *csv.headers()? != ["file", "verdict", "rust_test", "missing"][..] {
        return Err(format!("{MAP} must have the header file,verdict,rust_test,missing").into());
    }

    let mut rows = BTreeSet::new();
    let mut findings = Vec::new();
    for row in csv.records() {
        let row = row?;
        let file = &row[0];
        if !rows.insert(file.to_owned()) {
            findings.push(format!("{file} has a duplicate row"));
        }
        match (&row[1], row[2].is_empty(), row[3].is_empty()) {
            ("covered" | "partly", false, false) | ("gap" | "gone", true, false) => {}
            _ => findings.push(format!("{file} has an invalid verdict or missing evidence")),
        }
    }
    for file in files.difference(&rows) {
        findings.push(format!("{file} has no row"));
    }
    for file in rows.difference(&files) {
        findings.push(format!("{file} is not a Python file under tests/unit"));
    }
    if findings.is_empty() {
        Ok(files.len())
    } else {
        Err(findings.join("\n").into())
    }
}

fn indexed_python_files(root: &Path) -> Result<BTreeSet<String>, Box<dyn Error>> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--cached", "-z", "--", "tests/unit/"])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?
        .split('\0')
        .filter(|file| Path::new(file).extension().is_some_and(|ext| ext == "py"))
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    #[test]
    fn checks_the_map_in_both_directions_and_rejects_duplicates() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        git(root, &["init", "-q"]);
        fs::create_dir_all(root.join("tests/unit/nested")).unwrap();
        fs::create_dir_all(root.join("docs/plans")).unwrap();
        fs::write(root.join("tests/unit/nested/test_a.py"), "").unwrap();
        git(root, &["add", "--", "tests/unit/nested/test_a.py"]);
        let header = "file,verdict,rust_test,missing\n";
        let valid = "tests/unit/nested/test_a.py,covered,crate/tests.rs::test_a,\"Both reject a blank input, even with spaces.\"\n";
        fs::write(root.join(MAP), format!("{header}{valid}")).unwrap();
        assert_eq!(check(root).unwrap(), 1);

        fs::write(root.join("tests/unit/test_scratch.py"), "").unwrap();
        assert_eq!(check(root).unwrap(), 1);
        git(root, &["add", "--", "tests/unit/test_scratch.py"]);
        let error = check(root).unwrap_err().to_string();
        assert!(error.contains("test_scratch.py has no row"), "{error}");

        let stale = "tests/unit/test_old.py,gap,,No matching Rust test\n";
        fs::write(root.join(MAP), format!("{header}{valid}{valid}{stale}")).unwrap();
        let errors = check(root).unwrap_err().to_string();
        assert!(errors.contains("test_a.py has a duplicate row"), "{errors}");
        assert!(errors.contains("test_scratch.py has no row"), "{errors}");
        assert!(
            errors.contains("test_old.py is not a Python file"),
            "{errors}"
        );
    }
}
