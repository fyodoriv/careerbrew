//! rust-27b: compare the fast checker with the isolated Python oracle.
use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Output},
};

const HEADER: &str = "activation-manifest-v2\trevision\tpartial\n";
const NODE: &str = "node\tcli.run\trust-26\tsrc/careerbrew/cli.py\n";
const SOURCE: &str = "@cache\ndef run():\n    call()\n\ndef call():\n    pass\n";
const CALL: &str = "cross\tcli.run\thelper.call\t1\tcall()\n";
const FILE: &str = "src/careerbrew/cli.py";
const FIRST: &str = "2026-11-04-rust-activation-a.tsv";
const SECOND: &str = "2026-11-04-rust-activation-b.tsv";

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("docs/plans")).unwrap();
    fs::create_dir_all(root.join("src/careerbrew")).unwrap();
    fs::write(root.join(FILE), SOURCE).unwrap();
    fs::write(
        root.join("docs/plans").join(FIRST),
        format!("{HEADER}{CALL}"),
    )
    .unwrap();
    fs::write(
        root.join("docs/plans").join(SECOND),
        format!("{HEADER}{NODE}"),
    )
    .unwrap();
    dir
}

fn native(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .arg("check-activation-anchors")
        .args(args)
        .current_dir(root)
        .env_clear()
        .output()
        .unwrap()
}

fn compare(root: &Path, args: &[&str], code: i32) -> Output {
    let oracle = Command::new(repo().join(".venv/bin/python"))
        .arg("-I")
        .arg(repo().join("scripts/check-activation-anchors.py"))
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(oracle.status.code(), Some(code), "{oracle:?}");
    let actual = native(root, args);
    assert_eq!(actual, oracle);
    actual
}

#[test]
fn repository_tables_and_usage() {
    compare(repo(), &[], 0);
    let empty = tempfile::tempdir().unwrap();
    compare(repo(), &[empty.path().to_str().unwrap()], 2);
    compare(empty.path(), &["a", "b"], 2);
}

#[test]
fn edits_and_hints_across_tables() {
    let dir = fixture();
    let root = dir.path();
    let rows = format!("{HEADER}{CALL}unresolved\tcli.run\t1\tcall()\tdynamic\ndata\tsnapshot\tread\tcli.run\t1\tcall()\nlocal\tcli.run\tcli.call\t0\tdef run(\n");
    fs::write(root.join("docs/plans").join(FIRST), rows).unwrap();
    compare(root, &[], 0);
    fs::write(
        root.join(FILE),
        format!("{}{SOURCE}", "import os\r\n".repeat(40)),
    )
    .unwrap();
    compare(root, &[], 0);
    fs::write(
        root.join(FILE),
        SOURCE.replace("    call()", "# note\n    call()"),
    )
    .unwrap();
    let moved = compare(root, &[], 1);
    assert_eq!(
        String::from_utf8(moved.stderr)
            .unwrap()
            .matches("set the offset to 2")
            .count(),
        3
    );
    // Two matches at the same distance. Prefer the earlier one.
    fs::write(root.join(FILE), "def run(): call()\n\n    call()\n").unwrap();
    let tied = compare(root, &[], 1);
    assert!(String::from_utf8(tied.stderr)
        .unwrap()
        .contains("set the offset to 0"));
}

#[test]
fn class_decorator_and_boundary_checks() {
    let dir = fixture();
    let root = dir.path();
    let sources = format!(
        "{SOURCE}class Handler(Base):\n# margin\n    def guard(self):\n        return run()\n"
    );
    fs::write(root.join(FILE), &sources).unwrap();
    fs::write(
        root.join("docs/plans").join(SECOND),
        format!("{HEADER}{NODE}node\tcli.Handler.guard\trust-26\t{FILE}\n"),
    )
    .unwrap();
    let edges = format!("{HEADER}unresolved\tcli.run\t-1\t@cache\tcache\nlocal\tcli.Handler.guard\tcli.run\t1\trun()\n");
    fs::write(root.join("docs/plans").join(FIRST), &edges).unwrap();
    compare(root, &[], 0);
    for bad in [
        sources.replace("Handler", "Other"),
        sources.repeat(2),
        sources.replace("def run()", "def start()"),
    ] {
        fs::write(root.join(FILE), bad).unwrap();
        compare(root, &[], 1);
    }
    fs::write(root.join(FILE), sources).unwrap();
    for row in [
        "cross\tcli.run\tx\t3\tdef call():",
        "unresolved\tcli.run\t-1\tcache\tx",
        "data\ta\twrite\tcli.run\t9\t'x'",
    ] {
        fs::write(root.join("docs/plans").join(FIRST), format!("{edges}{row}")).unwrap();
        compare(root, &[], 1);
    }
}

#[test]
fn malformed_rows_and_multiple_findings() {
    let dir = fixture();
    let root = dir.path();
    for bad in [
        "",
        "activation-manifest-v1\trev\tpartial",
        "activation-manifest-v2\t \tpartial",
    ] {
        fs::write(root.join("docs/plans").join(FIRST), bad).unwrap();
        compare(root, &[], 1);
    }
    let bad = [
        "data\tsnapshot\tdelete\tcli.run\t1\tcall()",
        "local\tcli.run\t\t1\tcall()",
        "unresolved\tcli.run\t1\tcall()\t",
        "cross\tcli.missing\tx\t1\tcall()",
        "node\tjobs.run\trust-26\tsrc/careerbrew/cli.py",
        "node\tcli.x.y\trust-26\tsrc/careerbrew/cli.py",
        "node\tcli.y\t\tbad",
        "extra",
        "node\tcli.x\tx\tfile\t4",
    ]
    .join("\n");
    fs::write(
        root.join("docs/plans").join(FIRST),
        format!("{HEADER}{NODE}{bad}"),
    )
    .unwrap();
    compare(root, &[], 1);
    for raw in ["+1", "01", "-0", "900", "-900", "9223372036854775807", "１"] {
        fs::write(
            root.join("docs/plans").join(FIRST),
            format!("{HEADER}{}", CALL.replace('1', raw)),
        )
        .unwrap();
        compare(root, &[], 1);
    }
}

#[test]
fn unreadable_inputs_fail_closed() {
    let dir = fixture();
    let root = dir.path();
    let file = root.join(FILE);
    fs::write(&file, [255]).unwrap();
    compare(root, &[], 1);
    fs::remove_file(&file).unwrap();
    compare(root, &[], 1);
    fs::write(root.join("other.py"), SOURCE).unwrap();
    symlink(root.join("other.py"), &file).unwrap();
    compare(root, &[], 1);
    fs::write(root.join("docs/plans").join(FIRST), [255]).unwrap();
    compare(root, &[], 1);
    fs::remove_file(root.join("docs/plans").join(FIRST)).unwrap();
    fs::create_dir(root.join("docs/plans").join(FIRST)).unwrap();
    compare(root, &[], 1);
}

#[test]
fn reject_parent_symlinks_and_traversal_even_when_the_target_matches() {
    let dir = fixture();
    let root = dir.path();
    symlink(root.join("src/careerbrew"), root.join("src/careerbrew/sub")).unwrap();
    for (symbol, path) in [
        ("sub.cli.run", "sub/cli.py"),
        ("cli.run", "../careerbrew/cli.py"),
    ] {
        fs::write(root.join("docs/plans").join(FIRST), HEADER).unwrap();
        fs::write(
            root.join("docs/plans").join(SECOND),
            format!("{HEADER}node\t{symbol}\tx\tsrc/careerbrew/{path}\n"),
        )
        .unwrap();
        let result = native(root, &[]);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8(result.stderr)
            .unwrap()
            .contains("missing or not UTF-8"));
    }
}

#[test]
fn a_link_cannot_supply_an_activation_table() {
    let dir = fixture();
    let root = dir.path();
    fs::rename(root.join("docs/plans").join(FIRST), root.join("elsewhere")).unwrap();
    symlink(root.join("elsewhere"), root.join("docs/plans").join(FIRST)).unwrap();
    assert_eq!(native(root, &[]).status.code(), Some(1));
}
