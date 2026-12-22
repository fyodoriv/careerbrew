use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

const PIN: &str = "d5063e453e83d958945032f394fca2f7dbc64111";
const FIXTURE: &str = include_str!("../../../tests/fixtures/web/rust25-cases.json");

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn inputs(fixture: &Value) -> Value {
    let mut cases = json!({});
    let mut order = Vec::new();
    for case in fixture["cases"].as_array().unwrap() {
        if case["owner"] == "native" {
            let id = case["id"].as_str().unwrap();
            assert!(cases[id].is_null(), "duplicate case {id}");
            order.push(id);
            cases[id] = json!({"input":digest(&case.to_string())});
        }
    }
    assert!(!cases.as_object().unwrap().is_empty());
    json!({"revision":PIN, "seed":digest(&json!([fixture["seed"],order]).to_string()),"cases":cases})
}

const INBOX: &[&str] = &[
    "inbox-empty",
    "inbox-every-type",
    "inbox-signals",
    "inbox-expired-many",
];

type Rows = BTreeMap<String, String>;

// The change token hashes inodes and mtimes. During recording compare
// it byte for byte on a shared seed. A fresh replay has a new token.
fn capture(rows: &Rows, scratch: &Path) -> Rows {
    let base = scratch.to_str().unwrap();
    let real = scratch.canonicalize().unwrap();
    let mut versions = std::collections::BTreeSet::new();
    let mut answers = Rows::new();
    for (id, line) in rows {
        let mut portable = line
            .replace(real.to_str().unwrap(), "<root>")
            .replace(base, "<root>");
        if matches!(
            id.as_str(),
            "changes-ok" | "changes-localhost-host" | "changes-bad-days-setting"
        ) {
            let row: Value = serde_json::from_str(line).unwrap();
            let version = row["body"]["version"].as_str().unwrap();
            assert_eq!(version.len(), 16);
            assert!(version
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            assert_eq!(portable.matches(version).count(), 1);
            versions.insert(version.to_owned());
            portable = portable.replace(version, "<version>");
        }
        answers.insert(id.clone(), digest(&portable));
    }
    if rows.contains_key("changes-ok") {
        assert_eq!(versions.len(), 1, "change version moved without a write");
    }
    answers
}

fn compare(expected: &Rows, actual: &Rows, mode: &str) {
    assert_eq!(expected.len(), actual.len());
    let differing: Vec<_> = expected
        .iter()
        .filter(|(id, line)| actual.get(*id) != Some(*line))
        .map(|(id, _)| id)
        .collect();
    assert!(
        differing.is_empty(),
        "{mode}: web cases differ {differing:?}"
    );
}

// Keep the data path identical on both sides, since an answer can print it.
// The scratch directory belongs to this test only. Never print response bodies.
fn action_rows(
    root: &Path,
    scratch: &Path,
    reference: Option<&Path>,
    mode: &str,
    bins: &Path,
) -> std::collections::BTreeMap<String, String> {
    use std::process::Stdio;
    use wait_timeout::ChildExt;
    let checkout = reference.unwrap_or(root);
    let mut command = if reference.is_some() {
        let mut cmd = Command::new(checkout.join(".venv/bin/python"));
        cmd.args(["-I", "-B", "tests/oracles/rust25.py"]);
        cmd
    } else {
        Command::new(bins.join("web-component"))
    };
    let capture = scratch.join("responses");
    let mut child = command
        .current_dir(checkout)
        .arg("--all")
        .env_clear()
        .env("HOME", scratch.join("home"))
        .env("CAREERBREW_HOME", scratch.join("data"))
        .env("TMPDIR", scratch.join("tmp"))
        .env("CAREERBREW_KEY_FILE", scratch.join("keys/backup.key"))
        .env("CAREERBREW_EVENTS", if mode == "on" { "on" } else { "off" })
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("CAREERBREW_POSTHOG_KEY", "")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
        .env(
            "CAREERBREW_NOW",
            if mode == "naive" {
                "2026-11-20T10:00"
            } else {
                "2026-11-20T10:00:00+00:00"
            },
        )
        .env("PYTHONHASHSEED", "0")
        .env("CAREERBREW_NATIVE", "off")
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .env("PATH", scratch.join("tools"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(std::fs::File::create(&capture).unwrap())
        .spawn()
        .unwrap();
    let Some(status) = child
        .wait_timeout(std::time::Duration::from_secs(240))
        .unwrap()
    else {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("action comparison timed out (mode={mode})");
    };
    assert!(
        status.success(),
        "action comparison failed (mode={mode}): {status}"
    );
    let mut rows = std::collections::BTreeMap::new();
    for line in std::fs::read_to_string(capture).unwrap().lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let id = row["case"].as_str().unwrap();
        // #1255 compares only inbox views with an offset-free clock.
        // All native cases run in both ordinary clock modes.
        if mode == "naive" && !INBOX.contains(&id) {
            continue;
        }
        assert!(
            rows.insert(id.to_owned(), line.to_owned()).is_none(),
            "duplicate {id}"
        );
    }
    rows
}

#[test]
fn action_dispatch_matches_responses_and_event_order() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let bins = std::env::var_os("CB_WEB_BINS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let built = Command::new("cargo")
                .current_dir(root)
                .args([
                    "build",
                    "--locked",
                    "--offline",
                    "-p",
                    "careerbrew-web",
                    "-p",
                    "careerbrew-cli",
                    "--bin",
                    "web-component",
                    "--bin",
                    "careerbrew-native",
                ])
                .status()
                .unwrap();
            assert!(built.success());
            root.join("target/debug")
        });
    let tmp = tempfile::tempdir().unwrap();
    let scratch = tmp.path();
    for name in ["home", "keys", "tools"] {
        std::fs::create_dir(scratch.join(name)).unwrap();
    }
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let reference = std::env::var_os("CB_WEB_REFERENCE").map(PathBuf::from);
    if let Some(dir) = &reference {
        assert_eq!(
            std::fs::read_to_string(dir.join("revision"))
                .unwrap()
                .trim(),
            PIN
        );
    }
    let mut record = inputs(&fixture);
    let mut runs = Vec::new();
    for mode in ["off", "on", "naive"] {
        for name in ["data", "tmp"] {
            let dir = scratch.join(name);
            if dir.exists() {
                std::fs::remove_dir_all(&dir).unwrap();
            }
            std::fs::create_dir(dir).unwrap();
        }
        let oracle = reference.as_ref().map(|dir| {
            let rows = action_rows(root, scratch, Some(dir), mode, &bins);
            if mode == "on" {
                record["version"] = version(scratch);
                std::fs::remove_file(scratch.join("data/logs/events.jsonl")).unwrap();
            }
            rows
        });
        let native = action_rows(root, scratch, None, mode, &bins);
        if let Some(rows) = &oracle {
            compare(rows, &native, mode);
            if mode == "on" {
                assert_eq!(record["version"], version(scratch));
            }
        } else if mode == "on" {
            record["version"] = version(scratch);
        }
        let answers = capture(oracle.as_ref().unwrap_or(&native), scratch);
        let cases = record["cases"].as_object().unwrap();
        assert_eq!(
            answers.len(),
            if mode == "naive" {
                INBOX.len()
            } else {
                cases.len()
            }
        );
        assert!(answers.keys().all(|id| cases.contains_key(id)));
        for (id, hash) in answers {
            record["cases"][id][mode] = hash.into();
        }
        runs.push(native);
    }
    if let Some(dir) = &reference {
        std::fs::write(
            dir.join("answers.json"),
            serde_json::to_string_pretty(&record).unwrap() + "\n",
        )
        .unwrap();
    } else {
        let expected: Value = serde_json::from_slice(
            &std::fs::read(root.join("xtask/tests/fixtures/oracle/web.json")).unwrap(),
        )
        .unwrap();
        check_replay(&expected, &record);
    }
    let silent = &runs[0];
    for (id, expected) in [
        ("actions-run-config-show", 200),
        ("actions-run-unknown", 400),
    ] {
        let row: Value = serde_json::from_str(&silent[id]).unwrap();
        assert_eq!(row["status"], expected, "{id}");
    }
    let native = &runs[1];
    let mut actions = 0;
    let mut compared = 0;
    for case in fixture["cases"].as_array().unwrap() {
        if case["owner"] != "native" {
            continue;
        }
        let id = case["id"].as_str().unwrap();
        if case["path"].as_str().unwrap().starts_with("/api/actions/") {
            actions += 1;
            let row: Value = serde_json::from_str(&silent[id]).unwrap();
            let status = row["status"].as_u64().unwrap();
            assert!(matches!(status, 200 | 400), "{id}");
        } else if !["tasks-add-", "tasks-done-", "approvals-decide-", "teach-"]
            .iter()
            .any(|prefix| id.starts_with(prefix))
        {
            continue;
        }
        compared += 1;
    }
    assert!(
        actions >= 18 && compared >= 61,
        "{actions} actions and {compared} comparisons"
    );
    let row: Value = serde_json::from_str(&native["actions-run-config-show"]).unwrap();
    let events = row["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "cli.run");
    assert_eq!(events[0]["via"], "ui");
    assert_eq!(events[1]["event"], "web.act");
}

fn version(scratch: &Path) -> Value {
    let log = std::fs::read_to_string(scratch.join("data/logs/events.jsonl")).unwrap();
    let mut rows = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["v"].clone());
    let first = rows.next().unwrap();
    assert!(first.is_string() && rows.all(|v| v == first));
    first
}

fn check_replay(expected: &Value, record: &Value) {
    assert_eq!(expected["revision"], PIN);
    assert_eq!(
        expected["seed"], record["seed"],
        "stale web seed or order, record again"
    );
    assert_eq!(
        expected["version"], record["version"],
        "stale event version"
    );
    let cases = record["cases"].as_object().unwrap();
    assert_eq!(expected["cases"].as_object().unwrap().len(), cases.len());
    for (id, row) in cases {
        assert_eq!(
            &expected["cases"][id], row,
            "web case {id} changed, record again"
        );
    }
}

#[test]
fn rejects_drift_and_omissions() {
    let mut fixture = json!({"seed":{}, "cases":[{"id":"probe","owner":"native","path":"/a"}]});
    let mut record = inputs(&fixture);
    record["cases"]["probe"]["on"] = digest("a").into();
    for field in ["on", "input"] {
        let mut stale = record.clone();
        stale["cases"]["probe"][field] = digest("b").into();
        assert!(std::panic::catch_unwind(|| check_replay(&stale, &record)).is_err());
    }
    fixture["cases"][0]["path"] = "/b".into();
    assert_ne!(
        inputs(&fixture)["cases"]["probe"]["input"],
        record["cases"]["probe"]["input"]
    );
    let mut extra = record.clone();
    extra["cases"]["extra"] = json!({});
    assert!(std::panic::catch_unwind(|| check_replay(&extra, &record)).is_err());
}
