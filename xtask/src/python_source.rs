//! Read public source through directory descriptors. Do not follow symlinks.
use ruff_python_ast::{visitor::Visitor, Mod, PythonVersion};
use ruff_python_parser::{parse_unchecked, Mode, ParseOptions};
use rustix::fs::{open, openat, statat, AtFlags, FileType, Mode as FileMode, OFlags};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

fn invalid() -> io::Error {
    io::Error::other("expected a regular public source file")
}

fn inspect(root: &Path, path: &str, read: bool) -> io::Result<Option<File>> {
    let mut parts = path.split('/');
    if parts
        .clone()
        .any(|part| matches!(part, "" | "." | ".." | ".git" | "private" | "data"))
    {
        return Err(invalid());
    }
    let file = parts.next_back().ok_or_else(invalid)?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dirs = flags | OFlags::DIRECTORY;
    let mut parent = open(root, dirs, FileMode::empty())?;
    for part in parts {
        parent = openat(&parent, part, dirs, FileMode::empty())?;
    }
    let info = statat(&parent, file, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile {
        return Err(invalid());
    }
    if !read {
        return Ok(None);
    }
    let source = File::from(openat(
        &parent,
        file,
        flags | OFlags::NONBLOCK,
        FileMode::empty(),
    )?);
    if !source.metadata()?.is_file() {
        return Err(invalid());
    }
    Ok(Some(source))
}

pub fn regular(root: &Path, path: &str) -> io::Result<()> {
    inspect(root, path, false).map(|_| ())
}

pub fn read(root: &Path, path: &str) -> io::Result<String> {
    let mut text = String::new();
    inspect(root, path, true)?
        .ok_or_else(invalid)?
        .read_to_string(&mut text)?;
    Ok(text)
}

/// Use the same parser and target version as the teaching example checks.
pub fn visit(source: &str, visitor: &mut impl for<'a> Visitor<'a>) -> io::Result<()> {
    let options = ParseOptions::from(Mode::Module).with_target_version(PythonVersion::PY312);
    let parsed = parse_unchecked(source, options);
    let Mod::Module(module) = parsed.syntax() else {
        return Err(invalid());
    };
    if !parsed.has_no_syntax_errors() {
        return Err(io::Error::other("invalid Python syntax"));
    }
    visitor.visit_body(&module.body);
    Ok(())
}

#[cfg(test)]
mod session_contract {
    use super::{read, visit, Path, Visitor};
    use ruff_python_ast::{Expr, Stmt};
    use std::collections::BTreeMap;

    const NAMES: [&str; 2] = ["CONTRACT", "SHARED_CONTRACT"];

    #[derive(Default)]
    struct Contracts(BTreeMap<String, String>);

    impl<'a> Visitor<'a> for Contracts {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            // Only module-level assignments. Ruff joins adjacent literals
            // and decodes Python escapes without importing the application.
            let Stmt::Assign(assign) = stmt else { return };
            let [Expr::Name(name)] = assign.targets.as_slice() else {
                return;
            };
            let name = name.id.as_str();
            if !NAMES.contains(&name) {
                return;
            }
            let Expr::StringLiteral(text) = assign.value.as_ref() else {
                panic!("{name} must be a string literal");
            };
            assert!(
                self.0
                    .insert(name.to_owned(), text.value.to_string())
                    .is_none(),
                "duplicate {name}"
            );
        }
    }

    fn native(source: &str, name: &str) -> Option<String> {
        let prefix = format!("const {name}: &str = ");
        let mut literals = source.lines().filter_map(|line| line.strip_prefix(&prefix));
        let literal = literals.next()?.strip_suffix(';')?;
        assert!(literals.next().is_none(), "duplicate {name}");
        serde_json::from_str(literal).ok()
    }

    /// Python keeps the wording from before #50 and the question windows in #3160.
    fn since_50(text: &str) -> String {
        text.replace("the batched ask (`careerbrew day question recheck`) holds every session's questions.", "the batched ask (`careerbrew day question due`) holds every session's questions.")
        .replace(
            "agent session `<emoji> <name>`",
            "agent session `<emoji> <project>: <goal>`",
        )
        .replace(
            "<status and next step>",
            "<status and next step, then the Theory:, Metric:, Pivot:, Ambition:, Now: and Pivot reached: lines>",
        )
    }

    #[test]
    fn day_run_keeps_both_session_contracts() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        // The two can only drift while the Python file exists (#304).
        if crate::project::python_retired(root) {
            return;
        }
        let mut expected = Contracts::default();
        visit(
            &read(root, "src/careerbrew/work/sessions.py").unwrap(),
            &mut expected,
        )
        .unwrap();
        let source = read(root, "crates/cbcli/src/steps/rust29o_day_run.rs").unwrap();
        for name in NAMES {
            let actual = native(&source, name)
                .unwrap_or_else(|| panic!("missing one-line Rust literal for {name}"));
            assert!(
                expected.0.get(name).map(|text| since_50(text)) == Some(actual),
                "day run drifted from sessions.py for {name}"
            );
        }
    }

    #[test]
    fn session_contract_reader_catches_old_and_missing_text() {
        let source = r#"const SHARED_CONTRACT: &str = "old \"text\"\n";"#;
        let old = native(source, "SHARED_CONTRACT").unwrap();
        assert_eq!(old, "old \"text\"\n");
        assert!(native(source, "CONTRACT").is_none());
        let mut expected = Contracts::default();
        visit("SHARED_CONTRACT = ('new ' 'text')", &mut expected).unwrap();
        assert_eq!(expected.0["SHARED_CONTRACT"], "new text");
        assert_ne!(expected.0["SHARED_CONTRACT"], old);
    }
}
