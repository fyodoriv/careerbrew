use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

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
    let mut files = BTreeSet::new();
    collect(root, Path::new("tests/unit"), &mut files)?;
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

fn collect(root: &Path, dir: &Path, files: &mut BTreeSet<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let path = dir.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "py") {
            files.insert(
                path.to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_map_in_both_directions_and_rejects_duplicates() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        fs::create_dir_all(root.join("tests/unit/nested")).unwrap();
        fs::create_dir_all(root.join("docs/plans")).unwrap();
        fs::write(root.join("tests/unit/nested/test_a.py"), "").unwrap();
        let header = "file,verdict,rust_test,missing\n";
        let valid = "tests/unit/nested/test_a.py,covered,crate/tests.rs::test_a,\"Both reject a blank input, even with spaces.\"\n";
        fs::write(root.join(MAP), format!("{header}{valid}")).unwrap();
        assert_eq!(check(root).unwrap(), 1);

        fs::write(root.join("tests/unit/test_missing.py"), "").unwrap();
        let stale = "tests/unit/test_old.py,gap,,No matching Rust test\n";
        fs::write(root.join(MAP), format!("{header}{valid}{valid}{stale}")).unwrap();
        let errors = check(root).unwrap_err().to_string();
        assert!(errors.contains("test_a.py has a duplicate row"), "{errors}");
        assert!(errors.contains("test_missing.py has no row"), "{errors}");
        assert!(
            errors.contains("test_old.py is not a Python file"),
            "{errors}"
        );
    }
}
