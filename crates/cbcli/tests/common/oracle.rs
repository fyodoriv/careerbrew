//! Recorded parity for opted-in step suites. Only the pinned recorder runs
//! the Python and console comparisons. Normal runs exercise the real CLI.
use crate::common::{self, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::{cell::Cell, fs, path::PathBuf, process::Command, sync::Mutex};

const PIN: &str = "75c94762b77ba1e2d16a9cf10c5387bf71d2f06c";
const ZONE: &str = "UTC";
// Each test runs on a named thread. Only the recorder writes the suite file.
thread_local!(static CALL: Cell<usize> = const { Cell::new(0) });
static WRITE: Mutex<()> = Mutex::new(());

fn file() -> PathBuf {
    common::repo()
        .join("crates/cbcli/tests/common/oracle")
        .join(format!("{}.json", env!("CARGO_CRATE_NAME")))
}

fn recording() -> bool {
    std::env::var("CAREERBREW_STEP_RECORD").as_deref() == Ok(PIN)
}

fn read() -> Value {
    let suite: Value =
        serde_json::from_slice(&fs::read(file()).expect("recorded step suite")).unwrap();
    assert_eq!(suite["revision"], PIN);
    suite
}

fn record(key: &str, value: Value) {
    let _guard = WRITE.lock().unwrap();
    let mut suite = if file().exists() {
        read()
    } else {
        json!({"revision": PIN, "cases": {}})
    };
    let cases = suite["cases"].as_object_mut().unwrap();
    assert!(
        cases.insert(key.to_string(), value).is_none(),
        "duplicate case {key}"
    );
    fs::write(file(), serde_json::to_string_pretty(&suite).unwrap() + "\n").unwrap();
}

pub fn prepare_setup(setup: &Setup) -> Home {
    // A clock pin without an offset takes the machine's zone. The answers
    // must not depend on where they were recorded.
    std::env::set_var("CAREERBREW_TEST_ZONE", ZONE);
    common::prepare_step(setup, |home, scenario| {
        if recording() {
            common::python_setup(home, scenario);
        }
        for args in scenario.cli {
            if let ["plugin", "add", source] = **args {
                // Python stores an absolute checkout path. Keep the installed
                // synthetic lock portable and reuse the original fixture tree.
                let lock = home.data.join("plugins.lock.json");
                let key = format!("plugin/{}", scenario.id);
                if recording() {
                    let contents = fs::read_to_string(&lock)
                        .unwrap()
                        .replace(common::repo().to_str().unwrap(), "<repo>");
                    fs::write(&lock, &contents).unwrap();
                    record(&key, json!(contents));
                } else {
                    let suite = read();
                    let contents = suite["cases"][&key].as_str().unwrap();
                    let manifest: Value = serde_json::from_str(contents).unwrap();
                    let plugins = manifest["plugins"].as_object().unwrap();
                    assert_eq!(plugins.len(), 1, "expected one synthetic plugin");
                    let name = plugins.keys().next().unwrap();
                    assert_eq!(
                        std::path::Path::new(name).file_name().unwrap(),
                        name.as_str()
                    );
                    fs::write(lock, contents).unwrap();
                    let dir = home.data.join("plugins");
                    fs::create_dir_all(&dir).unwrap();
                    common::copy_tree(&common::repo().join(source), &dir.join(name));
                }
            } else if !recording() {
                let mut cmd = Command::new(common::BIN);
                common::base(&mut cmd, home);
                let output = cmd.args(*args).output().unwrap();
                assert!(
                    output.status.success(),
                    "{}: native setup {args:?}: {output:?}",
                    scenario.id
                );
            }
        }
    })
}

fn result(observed: &Observed) -> Value {
    json!({"code": observed.code, "stdout": observed.stdout, "files": observed.files, "events": observed.events})
}

fn compare(case: &Value, native: &Observed, must_serve: bool, label: &str) -> bool {
    let served = native.code != Some(64);
    let was_served = case["served"].as_bool().expect("recorded dispatch");
    assert!(!was_served || served, "{label}: native coverage regressed");
    if served {
        assert_eq!(
            case["python"],
            result(native),
            "{label}: observation mismatch"
        );
    } else {
        assert!(
            !must_serve && native.stdout.is_empty() && native.events.is_empty(),
            "{label}: invalid refusal"
        );
    }
    served
}

// A transfer or intake file lives under this case's random temporary
// directory. Preserve every component below that directory in the record.
fn portable_args(home: &Home, args: &[&str]) -> Vec<String> {
    args.iter()
        .map(|arg| {
            std::path::Path::new(arg)
                .strip_prefix(home._dir.path())
                .map(|path| format!("<root>/{}", path.display()))
                .unwrap_or_else(|_| (*arg).to_owned())
        })
        .collect()
}

pub fn assert_same(home: &Home, args: &[&str], must_serve: bool, label: &str) -> bool {
    compare_live(home, args, must_serve, label).1
}

/// During recording, return the observation from the live comparison.
/// Replay checks and returns the native result without running Python.
pub fn compare_live(home: &Home, args: &[&str], must_serve: bool, label: &str) -> (Observed, bool) {
    let thread = std::thread::current();
    let name = thread.name().expect("named test");
    let n = CALL.with(|count| count.replace(count.get() + 1));
    let key = format!("{name}#{n}");
    if recording() {
        let (want, served) = common::compare_live(home, args, must_serve, label);
        record(
            &key,
            json!({"args": portable_args(home, args), "label": label, "served": served, "python": result(&want)}),
        );
        return (want, served);
    }
    let suite = read();
    let case = &suite["cases"][&key];
    assert_eq!(
        case["args"],
        json!(portable_args(home, args)),
        "{key}: missing or stale arguments"
    );
    assert_eq!(case["label"], label, "{key}: stale case");
    let direct = common::observe(home, args, &Side::Native);
    let served = compare(case, &direct, must_serve, label);
    (direct, served)
}

#[test]
#[should_panic(expected = "observation mismatch")]
fn rejects_wrong_record() {
    let native = Observed {
        code: Some(0),
        stdout: "actual".into(),
        files: vec![],
        events: vec![],
    };
    let wrong =
        json!({"served":false, "python":{"code":0, "stdout":"wrong", "files":[], "events":[]}});
    compare(&wrong, &native, false, "planted error");
}

#[test]
fn recorded_refusal_can_be_served() {
    let native = Observed {
        code: Some(0),
        stdout: "ready".into(),
        files: vec![],
        events: vec![],
    };
    let case = json!({"served":false,"python":{"code":0,"stdout":"ready","files":[],"events":[]}});
    assert!(compare(&case, &native, false, "new native answer"));
}

#[test]
#[should_panic(expected = "native coverage regressed")]
fn recorded_service_cannot_be_refused() {
    let refusal = Observed {
        code: Some(64),
        stdout: String::new(),
        files: vec![],
        events: vec![],
    };
    let case = json!({"served":true,"python":{"code":0,"stdout":"ready","files":[],"events":[]}});
    compare(&case, &refusal, false, "lost native answer");
}
