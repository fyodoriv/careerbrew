use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn compare(dir: &Path, name: &str, args: &[&str]) -> Output {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../scripts")
        .join(format!("{name}.py"));
    let expected = Command::new("python3")
        .arg("-I")
        .arg(script)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .arg(name)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(result, expected);
    result
}

#[test]
fn ignored_paths_are_literal_and_renames_are_printable() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .current_dir(root)
            .args(args)
            .status()
            .unwrap()
            .success())
    };
    git(&["init", "-q"]);
    fs::create_dir_all(root.join("xtask/src")).unwrap();
    fs::create_dir_all(root.join("xtask/tests")).unwrap();
    fs::write(root.join(".gitignore"), "xtask/*/*\n!/xtask/src/main.rs\n").unwrap();
    fs::write(root.join("xtask/src/main.rs"), "").unwrap();
    git(&["add", "xtask/src/main.rs"]);
    fs::write(root.join("xtask/tests/ignored.txt"), "").unwrap();
    let run = || compare(root, "check-xtask-sources", &[]);
    assert!(run().status.success());
    for path in [
        "src/new.rs",
        "tests/a [*]?\\.rs",
        "tests/東京.rs",
        "tests/line\nbreak.rs",
        "tests/quote'\t.rs",
        "tests/zero\u{200b}width.rs",
    ] {
        fs::write(root.join("xtask").join(path), "").unwrap();
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        fs::write(
            root.join(std::ffi::OsStr::from_bytes(b"xtask/src/\xff.rs")),
            "",
        )
        .unwrap();
    }
    assert_eq!(run().status.code(), Some(1));
}

#[test]
fn actual_policy_and_synthetic_violations() {
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    assert!(compare(real, "policy-no-io", &[]).status.success());
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let dir = root.join("policy");
    let run = || compare(root, "policy-no-io", &["policy"]);
    assert_eq!(run().status.code(), Some(2));
    fs::create_dir_all(dir.join("src/bin")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[dependencies]\nserde_json='1'\n").unwrap();
    fs::write(dir.join("src/bin/driver.rs"), "use std::fs;\n").unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "// std::fs\nconst NOTE: &str=\"std::env\";\n/* std::env\nstd::io */\n",
    )
    .unwrap();
    assert!(run().status.success());
    fs::write(
        dir.join("src/other.rs"),
        r#"
use std::fs;
use std::{collections::HashMap, fs};
fn f() { let _ = std::fs::read("x"); }
fn f() -> Option<String> { std::env::var("X").ok() }
use std::process::Command;
use std::net::TcpStream;
use std::time::{SystemTime,Instant};
use rand::Rng;
use std::os; use std::io; use std::thread;
unsafe { println!("test"); }
env!("FOO"); include_str!("x");
"#,
    )
    .unwrap();
    fs::write(dir.join("build.rs"), "").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[dependencies]\nrand='1'\n[build-dependencies]\nother='1'\n",
    )
    .unwrap();
    let out = run();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("policy/src/other.rs:2: std::fs"));
}
