//! Recorded outputs of the retired Python gate scripts (rust-27b, #452).
//!
//! Each case keeps the exit code, stdout and stderr the Python oracle gave on
//! the same synthetic fixture, recorded while both tools ran side by side and
//! agreed. A case's key is
//! its test name and the number of the call inside that test, so the calls
//! must keep their order. Paths under the case folder are stored as `<root>`
//! (as given) or `<realroot>` (its real path).
#![allow(dead_code)]
use serde_json::{json, Map, Value};
use std::{
    cell::Cell,
    fs,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{ExitStatus, Output},
    sync::Mutex,
};

thread_local!(static CALL: Cell<usize> = const { Cell::new(0) });
static FILE_LOCK: Mutex<()> = Mutex::new(());

fn file(suite: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/oracle")
        .join(format!("{suite}.json"))
}

pub(super) fn key() -> String {
    let thread = std::thread::current();
    let name = thread.name().expect("a test runs on a named thread");
    let test = name.rsplit("::").next().unwrap();
    let n = CALL.with(|c| {
        let n = c.get();
        c.set(n + 1);
        n
    });
    format!("{test}#{n}")
}

/// The case folder as given and as its real path (they differ on macOS,
/// where the temporary folder is under a symbolic link), longest first.
fn roots(root: &Path) -> Vec<(String, &'static str)> {
    let mut all = vec![(root.display().to_string(), "<root>")];
    if let Ok(real) = root.canonicalize() {
        all.push((real.display().to_string(), "<realroot>"));
    }
    all.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
    all.dedup_by(|a, b| a.0 == b.0);
    all
}

fn text(bytes: &[u8], root: &Path) -> Value {
    let mut s = String::from_utf8(bytes.to_vec()).expect("recorded output is UTF-8");
    for (path, mark) in roots(root) {
        s = s.replace(&path, mark);
    }
    Value::String(s)
}

/// Phase one only: store what the oracle printed for the next call.
pub fn record(suite: &str, root: &Path, out: &Output) {
    save(&file(suite), key(), output(root, out));
}

pub(super) fn output(root: &Path, out: &Output) -> Value {
    json!({
        "code": out.status.code(),
        "stdout": text(&out.stdout, root),
        "stderr": text(&out.stderr, root),
    })
}

pub(super) fn save(path: &Path, key: String, case: Value) {
    let _guard = FILE_LOCK.lock().unwrap();
    let mut cases: Map<String, Value> = if path.exists() {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    } else {
        Map::new()
    };
    cases.insert(key, case);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
}

/// What the retired Python script printed for the next call, with `<root>`
/// written back as `root`.
pub fn expected(suite: &str, root: &Path) -> Output {
    decode(&case(suite, &key()), root)
}

pub(super) fn case(suite: &str, key: &str) -> Value {
    let mut cases: Map<String, Value> =
        serde_json::from_slice(&fs::read(file(suite)).expect("recorded oracle cases")).unwrap();
    cases
        .remove(key)
        .unwrap_or_else(|| panic!("no recorded oracle case {suite}/{key}"))
}

pub(super) fn decode(case: &Value, root: &Path) -> Output {
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let back = |field: &str| {
        case[field]
            .as_str()
            .unwrap()
            .replace("<realroot>", &real.display().to_string())
            .replace("<root>", &root.display().to_string())
            .into_bytes()
    };
    let code = case["code"].as_i64().expect("an exit code") as i32;
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: back("stdout"),
        stderr: back("stderr"),
    }
}
