use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;
use std::process::{Command, ExitCode};

const MAP: &str = "docs/plans/unit-test-map.csv";
const PROOFS: &str = "docs/plans/unit-test-proofs.csv";

pub fn command() -> ExitCode {
    // The map records which Rust test proves each Python test. Its rows stay as history.
    if careerbrew_xtask::project::python_retired(Path::new(".")) {
        println!("check-unit-test-map: retired: #304 removed the Python tests it maps");
        return ExitCode::SUCCESS;
    }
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
    let mut covered = BTreeSet::new();
    let mut retired = BTreeSet::new();
    let mut findings = Vec::new();
    for row in csv.records() {
        let row = row?;
        let file = &row[0];
        if !rows.insert(file.to_owned()) {
            findings.push(format!("{file} has a duplicate row"));
        }
        if &row[1] == "covered" {
            covered.insert(file.to_owned());
        }
        if &row[1] == "gone" && file.starts_with("tests/unit/") && file.ends_with(".py") {
            retired.insert(file.to_owned());
        }
        match (&row[1], row[2].is_empty(), row[3].is_empty()) {
            ("covered" | "partly", false, false) | ("gap" | "gone", true, false) => {}
            _ => findings.push(format!("{file} has an invalid verdict or missing evidence")),
        }
        // A test that moves or goes leaves its name here unless this refuses it.
        for name in row[2].split(';').map(str::trim).filter(|n| !n.is_empty()) {
            if !rust_test_exists(root, name) {
                findings.push(format!("{MAP}: {file}: no Rust test {name}"));
            }
        }
    }
    for file in files.difference(&rows) {
        findings.push(format!("{file} has no row"));
    }
    for file in rows
        .difference(&files)
        .filter(|file| !retired.contains(*file))
    {
        findings.push(format!("{file} is not a Python file under tests/unit"));
    }
    check_proofs(root, &files, &covered, &mut findings)?;
    if findings.is_empty() {
        Ok(files.len())
    } else {
        Err(findings.join("\n").into())
    }
}

/// A `covered` row lets the Python file go, so each of its test functions
/// needs a line that names a Rust test or explains a Python-only assertion.
/// An omitted detail is a note on that proof and cannot replace it.
fn check_proofs(
    root: &Path,
    files: &BTreeSet<String>,
    covered: &BTreeSet<String>,
    findings: &mut Vec<String>,
) -> Result<(), Box<dyn Error>> {
    let mut csv = csv::Reader::from_path(root.join(PROOFS))?;
    if *csv.headers()? != ["file", "function", "rust_test"][..] {
        return Err(format!("{PROOFS} must have the header file,function,rust_test").into());
    }
    let mut functions = BTreeMap::new();
    for file in files {
        let source = std::fs::read_to_string(root.join(file))?;
        functions.insert(file.as_str(), python_tests(&source));
    }
    let mut proven = BTreeSet::new();
    for line in csv.records() {
        let line = line?;
        let (file, function, rust_test) = (&line[0], &line[1], &line[2]);
        if functions
            .get(file)
            .is_none_or(|all| !all.contains(function))
        {
            findings.push(format!("{PROOFS}: {file} has no test function {function}"));
        }
        if let Some(reason) = rust_test.strip_prefix("not carried over:") {
            if reason.trim().is_empty() {
                findings.push(format!(
                    "{PROOFS}: {file} {function} needs an omission reason"
                ));
            }
            continue;
        }
        if rust_test
            .strip_prefix("Python internal:")
            .is_some_and(|reason| !reason.trim().is_empty())
        {
            // This assertion checks an implementation detail that leaves with Python.
        } else if !rust_test_exists(root, rust_test) {
            findings.push(format!("{PROOFS}: no Rust test {rust_test}"));
        } else if needs_live_python(root, rust_test) {
            findings.push(format!(
                "{PROOFS}: {rust_test} compares with live Python; move it to a recorded suite"
            ));
        }
        proven.insert((file.to_owned(), function.to_owned()));
    }
    for file in covered {
        for function in functions.get(file.as_str()).into_iter().flatten() {
            if !proven.contains(&(file.clone(), function.clone())) {
                findings.push(format!(
                    "{file} is covered, but {function} has no line in {PROOFS}"
                ));
            }
        }
    }
    Ok(())
}

/// A proof that starts Python and records no answers ends with the Python code.
/// In a source file only the named test counts. A file under `tests/` counts as
/// a whole, because its helpers start Python; `mod oracle;` records them.
fn needs_live_python(root: &Path, rust_test: &str) -> bool {
    let (path, name) = rust_test.split_once("::").unwrap_or((rust_test, ""));
    let mut source = std::fs::read_to_string(root.join(path)).unwrap_or_default();
    let in_source = path.split('/').any(|part| part == "src");
    if in_source {
        source = function_body(&source, name);
    }
    let code: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//"))
        .collect();
    if !in_source && code.contains(&"mod oracle;") {
        return false;
    }
    // A whole name: `hands_a_send_to_python(` is not `python(`.
    let uses = |name: &str| {
        code.iter().any(|line| {
            line.match_indices(name)
                .any(|(at, _)| !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    };
    // The harness setup runs each `cli` command with Python.
    let python_setup = code.contains(&"mod common;")
        && (uses("prepare_setup") || uses("prepare("))
        && code.iter().any(|line| {
            (line.starts_with("cli:") && !line.starts_with("cli: &[],"))
                // The shorthand names a `cli` variable.
                || *line == "cli,"
                || (line.contains("Setup {")
                    && (line.contains(" cli,") || line.contains(" cli }")))
        });
    python_setup || LIVE_PYTHON.iter().any(|name| uses(name))
}

/// What starts Python in a test: the two Python sides, the `common/mod.rs`
/// helpers that run them, and the interpreter itself.
const LIVE_PYTHON: [&str; 10] = [
    "Side::Python",
    "Side::Console",
    "assert_same",
    "compare_live",
    "assert_parity_after_init",
    "assert_console_tty",
    "check_refusals",
    "python(",
    "python_setup",
    ".venv/bin/python",
];

/// The lines of `fn name`, up to the brace that closes it. `rustfmt` puts that
/// brace at the indent of the `fn`.
fn function_body(source: &str, name: &str) -> String {
    let mut lines = source.lines().skip_while(|line| {
        let code = line.trim_start();
        let code = code.strip_prefix("async ").unwrap_or(code);
        code.strip_prefix("fn ").map(identifier) != Some(name)
    });
    let Some(first) = lines.next() else {
        return String::new();
    };
    let mut body = first.to_owned();
    if !first.ends_with('}') {
        let close = format!("{}}}", &first[..first.len() - first.trim_start().len()]);
        for line in lines.take_while(|line| *line != close) {
            body.push('\n');
            body.push_str(line);
        }
    }
    body
}

/// The test functions of a Python file. A method is `Class.name`, so that two
/// classes cannot share one proof.
fn python_tests(source: &str) -> BTreeSet<String> {
    let mut class = None;
    let mut tests = BTreeSet::new();
    for line in source.lines() {
        let code = line.trim_start();
        if let Some(rest) = line.strip_prefix("class ") {
            class = Some(identifier(rest));
        } else if line.starts_with("def ") || line.starts_with("async def ") {
            class = None;
        }
        let code = code.strip_prefix("async ").unwrap_or(code);
        let Some(name) = code.strip_prefix("def ").map(identifier) else {
            continue;
        };
        if name.starts_with("test_") {
            match class {
                Some(class) if line.starts_with(' ') => tests.insert(format!("{class}.{name}")),
                _ => tests.insert(name.to_owned()),
            };
        }
    }
    tests
}

fn identifier(text: &str) -> &str {
    let end = text.find(|c: char| !(c.is_alphanumeric() || c == '_'));
    &text[..end.unwrap_or(text.len())]
}

/// `path.rs::name`, where `name` is a function with a test attribute.
fn rust_test_exists(root: &Path, rust_test: &str) -> bool {
    let Some((path, name)) = rust_test.split_once(".rs::") else {
        return false;
    };
    let Ok(source) = std::fs::read_to_string(root.join(format!("{path}.rs"))) else {
        return false;
    };
    // An ignored test, or one behind a `cfg` other than `test`, may never run.
    let (mut test, mut off) = (false, false);
    for line in source.lines().map(str::trim) {
        if line.starts_with("#[") {
            test |= line == "#[test]" || line.starts_with("#[tokio::test");
            off |= line.starts_with("#[ignore")
                || (line.starts_with("#[cfg") && line != "#[cfg(test)]");
        } else if !(line.is_empty() || line.starts_with("//")) {
            let function = line.strip_prefix("async ").unwrap_or(line);
            if test && !off && function.strip_prefix("fn ").map(identifier) == Some(name) {
                return true;
            }
            (test, off) = (false, false);
        }
    }
    false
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
        fs::create_dir_all(root.join("crate")).unwrap();
        fs::write(root.join("crate/tests.rs"), "#[test]\nfn test_a() {}\n").unwrap();
        fs::write(root.join("tests/unit/nested/test_a.py"), "").unwrap();
        git(root, &["add", "--", "tests/unit/nested/test_a.py"]);
        let header = "file,verdict,rust_test,missing\n";
        let valid = "tests/unit/nested/test_a.py,covered,crate/tests.rs::test_a,\"Both reject a blank input, even with spaces.\"\n";
        fs::write(root.join(MAP), format!("{header}{valid}")).unwrap();
        fs::write(root.join(PROOFS), "file,function,rust_test\n").unwrap();
        assert_eq!(check(root).unwrap(), 1);

        // A name with no file, a gone function and a file alone are refused.
        for wrong in ["test_a", "crate/tests.rs::test_gone", "crate/tests.rs"] {
            let row = valid.replace(
                "crate/tests.rs::test_a",
                &format!("crate/tests.rs::test_a; {wrong}"),
            );
            fs::write(root.join(MAP), format!("{header}{row}")).unwrap();
            let error = check(root).unwrap_err().to_string();
            assert!(error.ends_with(&format!("no Rust test {wrong}")), "{error}");
        }
        fs::write(root.join(MAP), format!("{header}{valid}")).unwrap();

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
        git(
            root,
            &["rm", "--cached", "--", "tests/unit/test_scratch.py"],
        );
        let retired = "tests/unit/test_scratch.py,gone,,Retired after native coverage.\n";
        fs::write(root.join(MAP), format!("{header}{valid}{retired}")).unwrap();
        assert_eq!(check(root).unwrap(), 1);
    }

    #[test]
    fn a_covered_row_needs_a_real_proof_for_each_function() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        git(root, &["init", "-q"]);
        fs::create_dir_all(root.join("tests/unit")).unwrap();
        fs::create_dir_all(root.join("docs/plans")).unwrap();
        fs::create_dir_all(root.join("crates")).unwrap();
        fs::write(
            root.join("tests/unit/test_a.py"),
            "def test_one():\n    pass\n\nclass TestB:\n    async def test_two(self):\n        pass\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/a.rs"),
            concat!(
                "#[test]\n// why\nfn proves() {}\n\nfn helper() {}\n",
                "#[test]\n#[ignore]\nfn skipped() {}\n",
                "#[cfg(target_os = \"macos\")]\n#[test]\nfn elsewhere() {}\n",
            ),
        )
        .unwrap();
        git(root, &["add", "--", "tests/unit/test_a.py"]);
        fs::write(
            root.join(MAP),
            "file,verdict,rust_test,missing\ntests/unit/test_a.py,covered,crates/a.rs::proves,Both.\n",
        )
        .unwrap();
        let one = "tests/unit/test_a.py,test_one,crates/a.rs::proves\n";
        let two = "tests/unit/test_a.py,TestB.test_two,crates/a.rs::proves\n";
        let proofs = |lines: &str| {
            let text = format!("file,function,rust_test\n{lines}");
            fs::write(root.join(PROOFS), text).unwrap();
            check(root).map_err(|error| error.to_string())
        };
        assert_eq!(proofs(&format!("{one}{two}")), Ok(1));
        let note = "tests/unit/test_a.py,TestB.test_two,not carried over: exact retry delay\n";
        assert_eq!(proofs(&format!("{one}{note}{two}")), Ok(1));
        let error = proofs(&format!("{one}{note}")).unwrap_err();
        assert!(error.contains("TestB.test_two has no line"), "{error}");
        let blank = note.replace("exact retry delay", " ");
        let error = proofs(&format!("{one}{two}{blank}")).unwrap_err();
        assert!(error.contains("needs an omission reason"), "{error}");
        let stale = note.replace("TestB.test_two", "test_missing");
        let error = proofs(&format!("{one}{two}{stale}")).unwrap_err();
        assert!(error.contains("no test function test_missing"), "{error}");
        let internal =
            "tests/unit/test_a.py,TestB.test_two,Python internal: Python import routing\n";
        assert_eq!(proofs(&format!("{one}{internal}")), Ok(1));
        assert!(proofs(&format!(
            "{one}{}",
            internal.replace(" Python import routing", "")
        ))
        .is_err());

        let error = proofs(one).unwrap_err();
        assert!(error.contains("TestB.test_two has no line"), "{error}");

        let helper = "tests/unit/test_a.py,test_one,crates/a.rs::helper\n";
        let error = proofs(&format!("{helper}{two}")).unwrap_err();
        assert!(
            error.contains("no Rust test crates/a.rs::helper"),
            "{error}"
        );

        for name in ["skipped", "elsewhere"] {
            let line = format!("tests/unit/test_a.py,test_one,crates/a.rs::{name}\n");
            let error = proofs(&format!("{line}{two}")).unwrap_err();
            assert!(error.contains("no Rust test"), "{error}");
        }

        let live = "tests/unit/test_a.py,test_one,crates/live.rs::compares\n";
        let with = |file: &str| {
            let text = format!("{file}#[test]\nfn compares() {{}}\n");
            fs::write(root.join("crates/live.rs"), text).unwrap();
            proofs(&format!("{live}{two}"))
        };
        // The harness alone starts no Python.
        let native = concat!(
            "mod common;\n",
            "// Side::Python\n",
            "fn hands_it_to_python() {}\n",
            "fn home() { prepare_step(&Setup {\n",
            "cli: &[],\n",
            "}, dir(), |_, _| {}) }\n",
        );
        assert_eq!(with(native), Ok(1));
        for python in [
            "mod common;\nfn f() { observe(&h, ARGS, &Side::Python); }\n",
            "mod common;\nfn f() { assert_same(&h, ARGS, true, \"a\"); }\n",
            "mod common;\nfn f() { prepare_setup(&Setup {\ncli: SETUP,\n}); }\n",
            "mod common;\nfn f() { prepare_setup(&Setup {\ncli,\n}); }\n",
            "mod common;\nfn f() { prepare_setup(&Setup { id, cli, files }); }\n",
            "mod common;\nfn f() { check_refusals(&setup, COMMANDS); }\n",
        ] {
            let error = with(python).unwrap_err();
            assert!(error.contains("compares with live Python"), "{error}");
            assert_eq!(with(&format!("mod oracle;\n{python}")), Ok(1));
        }

        // In a source file, only the named test counts.
        fs::create_dir_all(root.join("crates/a/src")).unwrap();
        fs::write(
            root.join("crates/a/src/lib.rs"),
            concat!(
                "mod tests {\n",
                "    #[test]\n",
                "    fn native() {\n",
                "        run();\n",
                "    }\n",
                "\n",
                "    #[test]\n",
                "    fn live() {\n",
                "        Command::new(root.join(\".venv/bin/python\"));\n",
                "    }\n",
                "}\n",
            ),
        )
        .unwrap();
        let named = |name: &str| {
            let line = format!("tests/unit/test_a.py,test_one,crates/a/src/lib.rs::{name}\n");
            proofs(&format!("{line}{two}"))
        };
        assert_eq!(named("native"), Ok(1));
        let error = named("live").unwrap_err();
        assert!(error.contains("compares with live Python"), "{error}");

        let stale = "tests/unit/test_a.py,test_gone,crates/a.rs::proves\n";
        let error = proofs(&format!("{one}{two}{stale}")).unwrap_err();
        assert!(error.contains("has no test function test_gone"), "{error}");
    }
}
