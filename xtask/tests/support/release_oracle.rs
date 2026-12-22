//! Record only synthetic fixtures from the pinned release checks.
#![allow(dead_code)]
#[path = "oracle.rs"]
mod oracle;
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::Output,
};

const PIN: &str = "f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0";
const SUITE: &str = env!("CARGO_CRATE_NAME");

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
    with_files(root, args, &[], run)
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
        if value["executable"] == true {
            fs::set_permissions(target, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

pub fn check_args(case: &Value, args: &[&str]) {
    assert_eq!(case["args"], json!(args), "stale release arguments");
}

pub fn with_files(
    root: &Path,
    args: &[&str],
    paths: &[&str],
    run: impl FnOnce() -> Output,
) -> Output {
    let key = oracle::key();
    if recording() {
        let out = run();
        let mut case = oracle::output(root, &out);
        let mut files = json!({});
        for path in paths {
            collect(root, &root.join(path), &mut files);
        }
        case["args"] = json!(args);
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
        for (name, value) in case["files"].as_object().unwrap() {
            restore(root, paths, name, value);
        }
        oracle::decode(&case, root)
    }
}
