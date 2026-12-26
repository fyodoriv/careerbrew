//! Record only synthetic fixtures from the pinned release and receipt checks.
#![allow(dead_code)]
#[path = "oracle.rs"]
mod oracle;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::Output,
};

const PIN: &str = "f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0";
const SUITE: &str = env!("CARGO_CRATE_NAME");
// The recorded receipt answers came from these bytes of the retired
// `scripts/browser-test-receipts.sh` and `.py`, which PIN still holds.
const RECEIPT_SOURCES: [&str; 2] = [
    "9846cefbeac8abda6470cd6e6c767188e89747ddf32f83327624b43fe64bb210",
    "5e6e5866313ebbccf51e03cde1897aa7239e5f7fb70408d91ed65afb28fee974",
];

pub fn recording() -> bool {
    std::env::var_os("CB_RELEASE_REFERENCE").is_some()
}

pub fn pinned() -> PathBuf {
    let root = PathBuf::from(std::env::var_os("CB_RELEASE_REFERENCE").unwrap());
    assert_eq!(
        fs::read_to_string(root.join("revision")).unwrap().trim(),
        PIN
    );
    root
}

pub fn answer(root: &Path, args: &[&str], run: impl FnOnce() -> Output) -> Output {
    with_files(root, args, &[], "", run)
}

/// Replay a pinned fixture with its metadata under the native table name.
/// A detached commit and a copy of the actual index preserve dirty scanner cases.
/// No ref, recorded answer or original index changes.
pub fn cargo_tree(root: &Path, revision: &str, command: &mut std::process::Command) -> Output {
    let scratch = tempfile::tempdir().unwrap();
    let index = scratch.path().join("index");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(root)
            .env("GIT_INDEX_FILE", &index)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let cargo = root.join("Cargo.toml");
    let manifest = git(&["show", &format!("{revision}:pyproject.toml")]);
    fs::write(
        &cargo,
        manifest.replace("[project]", "[workspace.metadata.careerbrew]"),
    )
    .unwrap();
    git(&["read-tree", revision]);
    git(&["add", "Cargo.toml"]);
    let allow = root.join("config/public-readiness-allow.txt");
    if allow.exists() {
        let original = fs::read_to_string(&allow).unwrap();
        fs::write(
            &allow,
            original.replace("pyproject.toml", "pyproject.toml\nCargo.toml"),
        )
        .unwrap();
        git(&["add", "config/public-readiness-allow.txt"]);
        fs::write(&allow, original).unwrap();
    }
    let tree = git(&["write-tree"]);
    let commit = git(&["commit-tree", tree.trim(), "-m", "Cargo fixture"]);
    fs::copy(root.join(".git/index"), &index).unwrap();
    git(&["add", "Cargo.toml"]);
    let out = command
        .env("GIT_INDEX_FILE", index)
        .args(["--tree", commit.trim()])
        .output()
        .unwrap();
    fs::remove_file(cargo).unwrap();
    out
}

// All roots belong to a single synthetic test. Only capture explicitly
// requested paths. Never follow links or read a generated key.
fn collect(root: &Path, path: &Path, files: &mut Value) {
    let meta = fs::symlink_metadata(path).unwrap();
    let name = path.strip_prefix(root).unwrap().to_str().unwrap();
    if meta.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            collect(root, &entry.unwrap().path(), files);
        }
    } else if meta.is_symlink() {
        if name == "reference/public/link" {
            assert_eq!(fs::read_link(path).unwrap(), Path::new("omit/x.txt"));
            files[name] = json!("symlink");
        }
    } else {
        assert!(meta.is_file());
        let bytes = fs::read(path).unwrap();
        let hex: String = bytes.iter().map(|n| format!("{n:02x}")).collect();
        files[name] = json!({"bytes":hex,"executable":meta.permissions().mode()&0o111!=0});
        if SUITE == "browser_test_receipts" {
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            files[name]["private"] = json!(true);
        }
    }
}

fn restore(root: &Path, paths: &[&str], name: &str, value: &Value) {
    let path = Path::new(name);
    assert!(paths.iter().any(|base| path.starts_with(base)));
    let mut target = root.to_path_buf();
    for component in path.components() {
        let Component::Normal(part) = component else {
            panic!("unsafe fixture path")
        };
        target.push(part);
        assert!(!target.is_symlink());
    }
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    if value == "symlink" {
        assert_eq!(name, "reference/public/link");
        symlink("omit/x.txt", target).unwrap();
    } else {
        let hex = value["bytes"].as_str().unwrap();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        fs::write(&target, bytes).unwrap();
        if value["private"] == true {
            fs::set_permissions(target, fs::Permissions::from_mode(0o600)).unwrap();
        } else if value["executable"] == true {
            fs::set_permissions(target, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

// Only walk this test's synthetic checkout. Git commit timestamps, tool
// install prefixes and temporary directory names vary across runners.
fn fixture_files(root: &Path, dir: &Path, files: &mut Value) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let name = path.strip_prefix(root).unwrap().to_str().unwrap();
        let kind = entry.file_type().unwrap();
        if entry.file_name() == ".git" {
            continue;
        }
        if kind.is_dir() {
            files[name] = json!("directory");
            fixture_files(root, &path, files);
        } else if kind.is_symlink() {
            let target = fs::read_link(&path).unwrap();
            let target = match name {
                "bin/git" | "bin/dirname" => Path::new(target.file_name().unwrap()),
                _ => target.strip_prefix(root).unwrap_or(&target),
            };
            files[name] = json!({"link": target});
        } else {
            assert!(kind.is_file());
            files[name] = file_signature(&path);
        }
    }
}

fn file_signature(path: &Path) -> Value {
    let meta = fs::symlink_metadata(path).unwrap();
    assert!(meta.is_file());
    json!([
        meta.permissions().mode() & 0o111 != 0,
        digest(&fs::read(path).unwrap())
    ])
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn signature(root: &Path, args: &[&str], paths: &[&str], generator: &str) -> String {
    let mut files = json!({});
    fixture_files(root, root, &mut files);
    let hook = root.join(".git/hooks/pre-push");
    if hook.exists() {
        files[".git/hooks/pre-push"] = file_signature(&hook);
    }
    files.sort_all_objects();
    // The receipt fixtures contain reports, with no Git history.
    if SUITE == "browser_test_receipts" {
        assert!(!root.join(".git").exists());
        if recording() {
            let pinned = ["sh", "py"].map(|ext| {
                let path = pinned().join(format!("scripts/browser-test-receipts.{ext}"));
                digest(&fs::read(path).unwrap())
            });
            assert_eq!(pinned, RECEIPT_SOURCES, "the pin holds other scripts");
        }
        let inputs = (args, paths, generator, files, RECEIPT_SOURCES);
        return digest(&serde_json::to_vec(&inputs).unwrap());
    }
    // A dirty work tree, the index and HEAD~1 can each be different inputs.
    let git = |argv: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(argv)
            .output()
            .unwrap();
        assert!(out.status.success(), "fixture git {argv:?}");
        digest(&out.stdout)
    };
    let index = git(&["ls-files", "--stage", "-z"]);
    let history = git(&["log", "--all", "-z", "--format=%T%x00%B"]);
    let hooks = git(&[
        "config",
        "--local",
        "--default",
        "",
        "--get",
        "core.hooksPath",
    ]);
    digest(&serde_json::to_vec(&(args, paths, generator, files, index, history, hooks)).unwrap())
}

pub fn check_start(case: &Value, start: &str) {
    assert_eq!(case["start"], start, "stale release fixture, record again");
}

pub fn check_args(case: &Value, args: &[&str]) {
    assert_eq!(case["args"], json!(args), "stale release arguments");
}

// A full replay records consumed keys. Filtered cargo tests need only
// their own cases, so the suite runner owns the final completeness check.
fn mark_used(key: &str) {
    if let Some(path) = std::env::var_os("CB_REPLAY_USED") {
        use std::io::Write;
        let mut log = fs::OpenOptions::new().append(true).open(path).unwrap();
        log.lock().unwrap();
        writeln!(log, "{}", serde_json::to_string(key).unwrap()).unwrap();
    }
}

pub fn with_files(
    root: &Path,
    args: &[&str],
    paths: &[&str],
    generator: &str,
    run: impl FnOnce() -> Output,
) -> Output {
    let key = oracle::key();
    let start = signature(root, args, paths, generator);
    if recording() {
        let out = run();
        let mut case = oracle::output(root, &out);
        let mut files = json!({});
        for path in paths {
            collect(root, &root.join(path), &mut files);
        }
        case["args"] = json!(args);
        case["start"] = json!(start);
        case["files"] = files;
        case["revision"] = json!(PIN);
        oracle::save(
            &pinned().join("answers").join(format!("{SUITE}.json")),
            key,
            case,
        );
        out
    } else {
        let case = oracle::case(SUITE, &key);
        assert_eq!(case["revision"], PIN);
        check_args(&case, args);
        check_start(&case, &start);
        mark_used(&key);
        for (name, value) in case["files"].as_object().unwrap() {
            restore(root, paths, name, value);
        }
        oracle::decode(&case, root)
    }
}
