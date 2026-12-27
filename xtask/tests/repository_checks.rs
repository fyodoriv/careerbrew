#[path = "support/oracle.rs"]
mod oracle;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn native(dir: &Path, name: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .arg(name)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn source_guard(dir: &Path) -> Output {
    let actual = native(dir, "check-xtask-sources", &[]);
    if std::env::var_os("CB_RECORD_SOURCE_GUARD").is_some() {
        let source = Command::new("git")
            .args([
                "show",
                "f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0:scripts/check-xtask-sources.py",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        assert!(source.status.success());
        let script = dir.join("reference.py");
        fs::write(&script, source.stdout).unwrap();
        let expected = Command::new("python3")
            .arg("-I")
            .arg(script)
            .current_dir(dir)
            .output()
            .unwrap();
        assert_eq!(actual, expected);
        oracle::record("source_guard", dir, &expected);
    } else {
        assert_eq!(actual, oracle::expected("source_guard", dir));
    }
    actual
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
    let run = || source_guard(root);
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
    let bad = run();
    assert_eq!(bad.status.code(), Some(1));
    // Linux can also create a path with an invalid UTF-8 byte. The
    // diagnostic must escape it without disturbing the other lines.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        fs::write(
            root.join(std::ffi::OsStr::from_bytes(b"xtask/src/\xff.rs")),
            "",
        )
        .unwrap();
        let mut expected = bad;
        let text = String::from_utf8(expected.stderr).unwrap();
        expected.stderr = text.replacen("!/xtask/src/new.rs\n",
            "!/xtask/src/new.rs\nRename the file with non-printable characters first: 'xtask/src/\\udcff.rs'\n",1).into_bytes();
        assert_eq!(native(root, "check-xtask-sources", &[]), expected);
    }
}

#[test]
fn actual_policy_and_synthetic_violations() {
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let clean = native(real, "policy-no-io", &[]);
    assert!(clean.status.success(), "{clean:?}");
    assert!(String::from_utf8(clean.stdout)
        .unwrap()
        .ends_with("policy-no-io: 0 finding(s)\n"));
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let dir = root.join("policy");
    // Each synthetic case must print what the retired scripts/policy-no-io.py printed.
    let run = || {
        let out = native(root, "policy-no-io", &["policy"]);
        assert_eq!(out, oracle::expected("repository_checks", root));
        out
    };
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

/// A copy of the real policy crate, without build output, at `<tmp>/policy`.
fn policy_copy(tmp: &Path) -> PathBuf {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() == "target" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                copy(&path, &to.join(entry.file_name()));
            } else {
                fs::copy(&path, to.join(entry.file_name())).unwrap();
            }
        }
    }
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/policy");
    let dest = tmp.join("policy");
    copy(&crate_dir, &dest);
    dest
}

/// The controls of the retired tests/unit/test_policy_no_io.py.
#[test]
fn a_planted_io_use_in_the_real_crate_is_refused_and_named() {
    for (line, rule) in [
        ("use std::fs;", "std::fs"),
        ("fn f() { let _ = std::fs::read(\"x\"); }", "std::fs"),
        ("use std::{collections::HashMap, fs};", "std::{...} import"),
        (
            "fn f() -> Option<String> { std::env::var(\"X\").ok() }",
            "std::env",
        ),
        ("use std::process::Command;", "std::process"),
        ("use std::net::TcpStream;", "std::net"),
        (
            "fn f() { let _ = std::time::SystemTime::now(); }",
            "std::time",
        ),
        ("use rand::Rng;", "RNG"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let target = policy_copy(tmp.path()).join("src/text.rs");
        let text = fs::read_to_string(&target).unwrap();
        let count = text.lines().count();
        fs::write(
            &target,
            format!("{}\n{line}\n", text.lines().collect::<Vec<_>>().join("\n")),
        )
        .unwrap();
        let out = native(tmp.path(), "policy-no-io", &["policy"]);
        assert_eq!(out.status.code(), Some(1), "{line}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(
            stdout.contains(&format!("policy/src/text.rs:{}: {rule}", count + 1)),
            "{line}: {stdout}"
        );
    }
}

#[test]
fn a_mention_the_driver_and_an_impure_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let crate_dir = policy_copy(tmp.path());
    let check = || native(tmp.path(), "policy-no-io", &["policy"]);
    // The src/bin driver is the one IO edge and stays allowed.
    assert!(
        fs::read_to_string(crate_dir.join("src/bin/policy-vectors.rs"))
            .unwrap()
            .contains("std::fs")
    );
    assert!(check().status.success());
    // A mention in a comment or a string is not a use.
    let target = crate_dir.join("src/text.rs");
    let text = fs::read_to_string(&target).unwrap();
    fs::write(
        &target,
        format!("{text}// std::fs is refused here\nconst NOTE: &str = \"std::env\";\n"),
    )
    .unwrap();
    assert!(check().status.success());
    let manifest = crate_dir.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("[dependencies]\n"));
    fs::write(
        &manifest,
        text.replacen("[dependencies]\n", "[dependencies]\nrand = \"=0.8.5\"\n", 1),
    )
    .unwrap();
    let out = check();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("dependencies rand is not on the pure list"));
}

#[test]
fn the_gate_runs_the_native_policy_step() {
    let check =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/check.sh"))
            .unwrap();
    assert!(check.contains("step rust-policy-io cargo xtask policy-no-io\n"));
}

// The web recorder runs the pinned handler. A change on the working branch
// needs a new pin even when the native responses have not changed.
#[test]
fn pinned_web_sources_still_match() {
    use sha2::{Digest, Sha256};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // Recording reads this driver only from the archive. Keep its input
    // digest pinned even in a shallow replay checkout without that commit.
    let record: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("xtask/tests/fixtures/oracle/web.json")).unwrap(),
    )
    .unwrap();
    let driver = "tests/oracles/rust25.py";
    assert!(!root.join(driver).exists());
    assert_eq!(
        record["sources"][driver],
        "80ae28b9eaa63373b06f1f4c1a6d006449563d5747e147c8724e2f15fbcef36f"
    );
    // A full checkout still holds the driver: its bytes must match the pin.
    let revision = record["revision"].as_str().unwrap();
    let archived = Command::new("git")
        .current_dir(root)
        .args(["show", &format!("{revision}:{driver}")])
        .output()
        .unwrap();
    if archived.status.success() {
        let digest = format!("{:x}", Sha256::digest(&archived.stdout));
        assert_eq!(record["sources"][driver], digest, "{driver}");
    } else {
        // Only a shallow checkout may miss the commit.
        let shallow = Command::new("git")
            .current_dir(root)
            .args(["rev-parse", "--is-shallow-repository"])
            .output()
            .unwrap();
        assert_eq!(
            shallow.stdout, b"true\n",
            "{revision} is missing from a full checkout"
        );
    }
    if careerbrew_xtask::project::python_retired(root) {
        return;
    }
    let name = "src/careerbrew/server.py";
    let matches = |text: &[u8]| record["sources"][name] == format!("{:x}", Sha256::digest(text));
    let mut source = fs::read(root.join(name)).unwrap();
    assert!(
        matches(&source),
        "{name} changed since the web pin, record again"
    );
    source[0] ^= 1;
    assert!(!matches(&source), "accepted a changed {name}");
}

/// The prior-session selector must neither open files nor print input data.
#[test]
fn prior_selection_has_no_direct_io_or_output() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("selector");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"), "").unwrap();
    let file = root.join("src/prior_selection.rs");
    let source = include_str!("../../crates/sessions/src/prior_selection.rs");
    fs::write(&file, source).unwrap();
    let scan = || native(tmp.path(), "policy-no-io", &["selector"]);
    let out = scan();
    assert!(out.status.success(), "{out:?}");
    fs::write(
        file,
        format!("{source}\nuse std::fs::File;\nfn leak() {{ println!(\"canary\"); }}\n"),
    )
    .unwrap();
    let out = scan();
    assert_eq!(out.status.code(), Some(1));
    let findings = String::from_utf8(out.stdout).unwrap();
    assert!(findings.contains("std::fs") && findings.contains("print macro"));
}
