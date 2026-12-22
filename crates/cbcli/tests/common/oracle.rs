//! Recorded parity for opted-in step suites. Only the pinned recorder runs
//! the Python and console comparisons. Normal runs exercise the real CLI.
use crate::common::{self, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::{cell::Cell, fs, path::PathBuf, process::Command, sync::Mutex};

const PIN: &str = "7a3aa98ffb12d28af038aab77113b62b2bfed486";
const ZONE: &str = "UTC";
// Each test runs on a named thread. Only the recorder writes the suite file.
thread_local!(static CALL: Cell<usize> = const { Cell::new(0) });
static WRITE: Mutex<()> = Mutex::new(());

fn file() -> PathBuf {
    common::repo()
        .join("crates/cbcli/tests/common/oracle")
        .join(format!("{}.json", env!("CARGO_CRATE_NAME")))
}

pub fn recording() -> bool {
    std::env::var("CAREERBREW_STEP_RECORD").as_deref() == Ok(PIN)
}

pub(super) fn read() -> Value {
    let suite: Value =
        serde_json::from_slice(&fs::read(file()).expect("recorded step suite")).unwrap();
    assert_eq!(suite["revision"], PIN);
    suite
}

pub(super) fn record(key: &str, value: Value) {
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

/// Keep auxiliary Python probes behind the same pin as CLI answers.
pub fn answer(key: &str, probe: impl FnOnce() -> Value) -> Value {
    if recording() {
        let value = probe();
        record(key, value.clone());
        return value;
    }
    read()["cases"]
        .get(key)
        .unwrap_or_else(|| panic!("missing probe {key}"))
        .clone()
}

pub fn setup_command(home: &Home, args: &[&str]) -> Command {
    if recording() {
        let mut cmd = common::python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off");
        return cmd;
    }
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(args);
    if args.first() == Some(&"start") {
        cmd.env("CAREERBREW_NOTIFY", "off");
    }
    cmd
}

#[allow(dead_code)]
pub fn checkup_fixture(h: &mut Home) {
    common::synthetic_index(h);
    // macOS probes sysctl even for a matching CPU. Exercise the same
    // successful architecture check as Linux with a restricted tool path.
    common::fake_tools(h, &[("sysctl", "echo 0")]);
    let cpu = match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        arch => arch,
    };
    h.aliases.push((
        format!("venv architecture {cpu} on {cpu} hardware"),
        "venv architecture on matching hardware",
    ));
}

pub fn prepare_setup(setup: &Setup) -> Home {
    // A clock pin without an offset takes the machine's zone. The answers
    // must not depend on where they were recorded.
    std::env::set_var("CAREERBREW_TEST_ZONE", ZONE);
    // Sealed plugin locks contain the canonical home path. Its length
    // changes ciphertext size. Keep the same path length on Linux and
    // macOS (where /tmp is a symlink), with a fresh random name per case.
    let root = fs::canonicalize("/tmp").unwrap();
    let random = 32usize.checked_sub(root.as_os_str().len()).unwrap();
    assert!(random >= 12);
    let dir = tempfile::Builder::new()
        .prefix("step-")
        .rand_bytes(random)
        .tempdir_in(root)
        .unwrap();
    let mut home = common::prepare_step(setup, dir, |home, scenario| {
        if recording() {
            common::python_setup(home, scenario);
        }
        for args in scenario.cli {
            if let ["plugin", "add", source] = **args {
                // Python stores an absolute checkout path. Keep the installed
                // synthetic lock portable and reuse the original fixture tree.
                let lock = home.data.join("plugins.lock.json");
                let key = format!("plugin/{}", scenario.id);
                let saved = answer(&key, || {
                    let contents = fs::read_to_string(&lock)
                        .unwrap()
                        .replace(common::repo().to_str().unwrap(), "<repo>");
                    fs::write(&lock, &contents).unwrap();
                    json!(contents)
                });
                if !recording() {
                    let contents = saved.as_str().unwrap();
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
            } else if let ["config", "set", "serve_port", port] = **args {
                assert!(home.data.join(".plaintext").exists());
                let path = home.data.join("settings.yaml");
                let saved = answer(&format!("settings/{}", scenario.id), || {
                    let text = fs::read_to_string(&path).unwrap();
                    assert!(text.contains(&format!("serve_port: {port}")));
                    json!(text.replace(&format!("serve_port: {port}"), "serve_port: <port>"))
                });
                if !recording() {
                    fs::write(path, saved.as_str().unwrap().replace("<port>", port)).unwrap();
                    fs::write(home.data.join(".settings.yaml.lock"), "").unwrap();
                }
            } else if !recording() {
                if *args == ["data", "encrypt"] {
                    let keys = |create| {
                        careerbrew_vault::synthetic::key_for_data(
                            &home.data,
                            std::path::Path::new(&home.key),
                            create,
                        )
                    };
                    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
                    careerbrew_vault::bulk::encrypt_all(&store).unwrap();
                    continue;
                }
                if *args == ["machine", "set", "corporate"] {
                    let keys = |create| {
                        careerbrew_vault::synthetic::key_for_data(
                            &home.data,
                            std::path::Path::new(&home.key),
                            create,
                        )
                    };
                    careerbrew_vault::store::Store::new(&home.data, true, &keys)
                        .write_text(
                            &home.data.join("machine.yaml"),
                            "role: corporate\nlabel: corporate\n",
                        )
                        .unwrap();
                    continue;
                }
                // Build the synthetic plugin first, then supply the profile
                // and terms to the readiness command being tested.
                let mut inputs = Vec::new();
                if args.starts_with(&["plugin", "new"]) {
                    for rel in ["profile.yaml", "sensitive-terms.txt"] {
                        let target = home.data.join(rel);
                        if target.exists() {
                            let saved = home._dir.path().join(rel);
                            fs::rename(&target, &saved).unwrap();
                            inputs.push((saved, target));
                        }
                    }
                }
                let output = setup_command(home, args).output().unwrap();
                for (saved, target) in inputs {
                    fs::rename(saved, target).unwrap();
                }
                assert!(
                    output.status.success(),
                    "{}: native setup {args:?}: {output:?}",
                    scenario.id
                );
            }
        }
    });
    // Match the synthetic home before its parent. No recorded argument
    // or output should look like a real user's home directory.
    home.aliases
        .push((home.home.display().to_string(), "<home>"));
    home.aliases
        .push((home._dir.path().display().to_string(), "<root>"));
    home
}

pub fn result(observed: &Observed) -> Value {
    // The new-user help includes the public feedback destination. Compare
    // the exact bytes without duplicating an account name in each record.
    let stdout = if observed.stdout.contains("gh issue create -R ") {
        json!({"sha256": careerbrew_day::sha256_hex(&observed.stdout)})
    } else {
        json!(observed.stdout)
    };
    json!({"code": observed.code, "stdout": stdout, "files": observed.files, "events": observed.events})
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
pub fn portable_args(home: &Home, args: &[&str]) -> Vec<String> {
    if let ["pair", "join", key] = args {
        let marker = if key.len() == 44 {
            "<pair-key>"
        } else {
            "<invalid-key>"
        };
        return vec!["pair".into(), "join".into(), marker.into()];
    }
    // Some inputs put the path after a source name or URL.
    args.iter()
        .map(|arg| {
            common::portable((*arg).into(), &home.aliases)
                .replace(common::repo().to_str().unwrap(), "<repo>")
                .replace(home._dir.path().to_str().unwrap(), "<root>")
        })
        .collect()
}

pub fn next_case() -> String {
    let thread = std::thread::current();
    let name = thread.name().expect("named test");
    let n = CALL.with(|count| count.replace(count.get() + 1));
    format!("{name}#{n}")
}

/// A planted difference uses a separate Python input as the control.
#[allow(dead_code)]
pub fn control(home: &Home, args: &[&str]) -> Observed {
    let key = next_case();
    let saved = answer(&key, || {
        let want = common::observe(home, args, &Side::Python);
        json!({"args":portable_args(home,args), "control":result(&want)})
    });
    assert_eq!(
        saved["args"],
        json!(portable_args(home, args)),
        "{key}: stale control"
    );
    observed(saved["control"].clone())
}

#[allow(dead_code)]
pub fn observed(mut value: Value) -> Observed {
    Observed {
        code: serde_json::from_value(value["code"].take()).unwrap(),
        stdout: serde_json::from_value(value["stdout"].take()).unwrap(),
        files: serde_json::from_value(value["files"].take()).unwrap(),
        events: serde_json::from_value(value["events"].take()).unwrap(),
    }
}

pub fn assert_same(home: &Home, args: &[&str], must_serve: bool, label: &str) -> bool {
    compare_live(home, args, must_serve, label).1
}

/// During recording, return the observation from the live comparison.
/// Replay checks and returns the native result without running Python.
pub fn compare_live(home: &Home, args: &[&str], must_serve: bool, label: &str) -> (Observed, bool) {
    let key = next_case();
    if recording() {
        // These handlers require the console and binary to share a checkout
        // for local knowledge. The frozen console runs in a different tree.
        let (want, served) =
            if must_serve && matches!(args, ["ladder", "import", ..] | ["prep", "check", ..]) {
                let want = common::observe(home, args, &Side::Python);
                let native = common::observe(home, args, &Side::Native);
                assert_ne!(native.code, Some(64), "{label}: native refusal");
                assert_eq!(native, want, "{label} natively");
                let mut console = common::observe(home, args, &Side::Console);
                assert!(console.events.remove(0).contains("cli.native_unsupported"));
                assert_eq!(console, want, "{label} via the frozen console");
                (want, true)
            } else {
                common::compare_live(home, args, must_serve, label)
            };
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
    if args.first() == Some(&"checkup") && common::repo().join("web/dist/index.html").is_file() {
        return checkup_with_a_web_build(case, direct, label);
    }
    let served = compare(case, &direct, must_serve, label);
    (direct, served)
}

/// `checkup` has a row for the web build of this checkout. The answers were
/// recorded without a build, and the replay step of `native-cli` runs before
/// one exists, so it compares every byte. The later nextest run has a build,
/// which changes that row, the counts and the page. Compare the rest there.
fn checkup_with_a_web_build(case: &Value, native: Observed, label: &str) -> (Observed, bool) {
    let served = native.code != Some(64);
    let was_served = case["served"].as_bool().expect("recorded dispatch");
    assert!(!was_served || served, "{label}: native coverage regressed");
    if !served {
        return (native, false);
    }
    let names = |files: &[String]| -> Vec<String> {
        let name = |line: &String| line.split(' ').next().unwrap().to_owned();
        files.iter().map(name).collect()
    };
    let want = observed(case["python"].clone());
    assert_eq!(names(&native.files), names(&want.files), "{label}: files");
    assert_eq!(native.events.len(), want.events.len(), "{label}: events");
    let rows = |text: &str| -> Vec<String> {
        let row = |line: &&str| line.starts_with("pass  ") || line.starts_with("FAIL  ");
        let web = |line: &str| line.contains("web app built (web/dist)");
        let shown = |line: &str| (if web(line) { "web build" } else { line }).to_owned();
        text.lines().filter(row).map(shown).collect()
    };
    let recorded = rows(&want.stdout);
    assert_eq!(rows(&native.stdout), recorded, "{label}: rows");
    // The web build row alone can turn exit 1 into exit 0.
    if recorded.iter().any(|row| row.starts_with("FAIL  ")) {
        assert_eq!(native.code, want.code, "{label}: exit");
    }
    (native, true)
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
