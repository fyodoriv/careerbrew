//! Keep Python unit tests out of the Rust test tree (#2767).
use std::path::Path;
use std::process::{Command, ExitCode};

fn python_tests(root: &Path) -> std::io::Result<Vec<String>> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "-z",
            "--",
            ":(glob)**/tests/**/*.py",
            ":(glob)**/test_*.py",
            ":(glob)**/*_test.py",
            ":(glob)**/conftest.py",
        ])
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect())
}

pub fn command() -> ExitCode {
    match python_tests(Path::new(".")) {
        Ok(files) if files.is_empty() => {
            println!("check-unit-test-map: 0 Python test files");
            ExitCode::SUCCESS
        }
        Ok(files) => {
            for file in files {
                eprintln!("check-unit-test-map: {file}: add the test in Rust");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("check-unit-test-map: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_new_python_tests_and_fixtures_but_allows_rust_tests_and_product_python() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        let add = |path: &str| {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
            git(&["add", "--", path]);
        };
        git(&["init", "-q"]);
        add("src/careerbrew/work.py");
        add("crates/example/tests/example.rs");
        assert!(python_tests(root).unwrap().is_empty());

        let paths = [
            "crates/example/tests/nested/helper.py",
            "src/careerbrew/test_new.py",
            "tests/unit/conftest.py",
            "tests/unit/test_new.py",
        ];
        for path in paths {
            add(path);
        }
        assert_eq!(python_tests(root).unwrap(), paths);
    }
}
