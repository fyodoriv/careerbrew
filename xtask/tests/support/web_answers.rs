#[path = "../../../crates/cbcli/tests/common/interview_text.rs"]
mod interview_text;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

const PIN: &str = "175926a473336fd234bf7614cb7d268c543d2cec";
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

const NAIVE_CASES: &[&str] = &[
    "pm-draft-save",
    "inbox-empty",
    "inbox-every-type",
    "inbox-signals",
    "inbox-expired-many",
];

type Rows = BTreeMap<String, String>;

// #3160 changed the settings hint. Compare every other byte, including
// the length the server would have sent with the recorded command name.
fn recorded_checkup(line: &str, row: &Value) -> String {
    let hint = "repo health Dashboard on claude.ai: /work checkup refreshes it from";
    let old = hint.replace("/work checkup", "/careerbrew-checkup");
    let count = row["body"].to_string().matches(hint).count();
    assert!(count > 0, "missing checkup hint in {}", row["case"]);
    assert_eq!(line.matches(hint).count(), count);
    let extra = count * (old.len() - hint.len());
    adjust_length(row, line.replace(hint, &old), |length| length + extra)
}

// An answer can hold the scratch path, and the length of that path differs
// per host. Count the body as if the path were the text "<root>".
fn portable_length(line: &str, portable: String, roots: [&str; 2]) -> String {
    let row: Value = serde_json::from_str(line).unwrap();
    let body = row["body"].to_string();
    let short = roots
        .iter()
        .fold(body.clone(), |text, root| text.replace(root, "<root>"));
    let extra = body.len() - short.len();
    if extra == 0 {
        return portable;
    }
    adjust_length(&row, portable, |length| length - extra)
}

fn adjust_length(row: &Value, portable: String, adjust: impl FnOnce(usize) -> usize) -> String {
    let headers = row["headers"].as_array().unwrap();
    let length = headers
        .iter()
        .find(|header| header[0] == "content-length")
        .unwrap()[1]
        .as_str()
        .unwrap();
    let field = |value: &str| format!(r#"["content-length","{value}"]"#);
    assert_eq!(portable.matches(&field(length)).count(), 1);
    let fixed = adjust(length.parse().unwrap());
    portable.replace(&field(length), &field(&fixed.to_string()))
}

/// The action catalog of the last recorded Python run.
const PYTHON_CATALOG: &str = "work-usage-v28";
/// Every later catalog, the newest first. `catalog_successors.rs` proves each step.
const CATALOG_CHAIN: &str = include_str!("../fixtures/capture/catalog-chain.in");

/// Intentional difference: the actions changed after Python was recorded.
/// The answer must hold the newest frozen catalog, byte length included.
/// Then the recorded catalog takes its place, so the rest is still compared.
fn recorded_catalog(line: &str) -> String {
    let frozen = |revision: &str| -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/capture")
            .join(format!("http-reference-{revision}.json"));
        let answers: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        answers[0].clone()
    };
    let newest = frozen(CATALOG_CHAIN.split('"').nth(1).unwrap());
    let python = frozen(PYTHON_CATALOG);
    let mut row: Value = serde_json::from_str(line).unwrap();
    assert!(
        row["body"] == newest["body"],
        "the action catalog has no frozen successor"
    );
    // Issue messages are discoverable in the catalog but require a calling chat.
    for command in ["board.add", "board.next"] {
        let action = row["body"]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["name"] == command)
            .unwrap();
        assert_eq!(action["ui"], false);
        assert!(action["terminal_only"].is_string());
    }
    row["body"] = python["body"].clone();
    let headers = row["headers"].as_array_mut().unwrap();
    let length = headers
        .iter_mut()
        .find(|header| header[0] == "content-length")
        .unwrap();
    assert_eq!(length[1], newest["headers"]["content-length"]);
    length[1] = python["headers"]["content-length"].clone();
    row.to_string()
}

/// Intentional difference (#784). Restore the two omitted rounds from
/// the frozen example. The digest still checks all other fields and headers.
fn recorded_loop(id: &str, line: &str) -> String {
    let mut row: Value = serde_json::from_str(line).unwrap();
    let body = &mut row["body"];
    let old = interview_text::recorded(&body.to_string());
    let delta = old.len() as isize - body.to_string().len() as isize;
    *body = serde_json::from_str(&old).unwrap();
    let extra = match id {
        "interviews-list" => {
            let typical = body["patterns"]["typical_order"].as_array_mut().unwrap();
            assert!(!typical.contains(&json!("team-match")));
            typical.push("team-match".into());
            14
        }
        "interview-unknown" => {
            let cases: Value = serde_json::from_str(include_str!(
                "../../../crates/cbcli/tests/common/oracle/rows_2088_component_answers.json"
            ))
            .unwrap();
            let example =
                &cases["cases"]["team/views"]["answer"]["/api/interviews/example"]["body"];
            for (at, name) in [(3, "take-home"), (7, "team-match")] {
                let step = &example["loop"][at];
                assert_eq!(step["id"], name);
                for key in step["sources"].as_array().unwrap() {
                    let key = key.as_str().unwrap();
                    if key != "interviewing-interviewing-io-google-inte" {
                        assert!(body["source_list"].get(key).is_none());
                        body["source_list"][key] = example["source_list"][key].clone();
                    }
                }
                body["loop"]
                    .as_array_mut()
                    .unwrap()
                    .insert(at, step.clone());
            }
            // Wire lengths of the removed rounds and their exclusive sources.
            3888 + 2457
        }
        _ => 0,
    };
    let headers = row["headers"].as_array_mut().unwrap();
    let length = headers
        .iter_mut()
        .find(|header| header[0] == "content-length")
        .unwrap();
    let now = length[1].as_str().unwrap().parse::<isize>().unwrap();
    length[1] = (now + delta + extra).to_string().into();
    row.to_string()
}

fn change_token(line: &str) -> String {
    let row: Value = serde_json::from_str(line).unwrap();
    let version = row["body"]["version"].as_str().unwrap();
    assert_eq!(version.len(), 16);
    assert!(version
        .bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert_eq!(line.matches(version).count(), 1);
    version.to_owned()
}

// The change token hashes inodes and mtimes. A fresh replay has a new token.
fn capture(rows: &Rows, scratch: &Path) -> Rows {
    let base = scratch.to_str().unwrap();
    let real = scratch.canonicalize().unwrap();
    let mut versions = std::collections::BTreeSet::new();
    let mut answers = Rows::new();
    for (id, line) in rows {
        let mut portable = line
            .replace(real.to_str().unwrap(), "<root>")
            .replace(base, "<root>");
        portable = portable_length(line, portable, [real.to_str().unwrap(), base]);
        if id == "actions-catalog" {
            portable = recorded_catalog(&portable);
        }
        if matches!(
            id.as_str(),
            "interviews-list" | "interview-unknown" | "interview-known" | "interview-by-name"
        ) {
            portable = recorded_loop(id, &portable);
        }
        if matches!(
            id.as_str(),
            "changes-ok" | "changes-localhost-host" | "changes-bad-days-setting"
        ) {
            let version = change_token(line);
            portable = portable.replace(&version, "<version>");
            versions.insert(version);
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
        let mut cmd = Command::new(
            std::env::var_os("CB_WEB_PYTHON").expect("CB_WEB_PYTHON names the recorder"),
        );
        cmd.args(["-I", "-B"])
            .arg(checkout.join("tests/oracles/rust25.py"));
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
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(scratch.join("data")),
        )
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
        .env("TZ", std::env::var_os("TZ").unwrap_or_else(|| "UTC".into()))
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
        // Exercise inbox views and PM save with an offset-free clock.
        // All native cases run in both ordinary clock modes.
        if mode == "naive" && !NAIVE_CASES.contains(&id) {
            continue;
        }
        let line = if reference.is_none()
            && matches!(
                id,
                "actions-run-config-show"
                    | "actions-run-values-falsy"
                    | "config-get"
                    | "config-get-stored"
                    | "config-post-bool"
                    | "config-post-ok"
            ) {
            recorded_checkup(line, &row)
        } else if reference.is_none() && id.starts_with("goals-") {
            // Intentional difference #3203: check the local day, then compare
            // every other field and the original wire length with Python.
            let mut answer = row.clone();
            let body = answer["body"].as_object_mut().unwrap();
            assert_eq!(body.remove("today"), Some(json!("2026-11-20")), "{id}");
            let length = answer["headers"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|header| header[0] == "content-length")
                .unwrap();
            let bytes: usize = length[1].as_str().unwrap().parse().unwrap();
            length[1] = (bytes - r#", "today": "2026-11-20""#.len())
                .to_string()
                .into();
            answer.to_string()
        } else {
            line.to_owned()
        };
        assert!(rows.insert(id.to_owned(), line).is_none(), "duplicate {id}");
    }
    if reference.is_none() && mode != "naive" {
        // Intentional difference from Python (#3376). Only the third successful
        // poll writes settings in its setup. Check that change before comparing
        // every other byte against the recording, which used one token for all three.
        let before = change_token(&rows["changes-ok"]);
        let repeated = change_token(&rows["changes-localhost-host"]);
        let answer = rows.get_mut("changes-bad-days-setting").unwrap();
        let written = change_token(answer);
        check_versions(&before, &repeated, &written);
        *answer = answer.replace(&written, &before);
    }
    rows
}

fn web_bins() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::env::var_os("CB_WEB_BINS")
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
        })
}

#[test]
fn action_dispatch_matches_responses_and_event_order() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let bins = web_bins();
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
    if let Some(dir) = &reference {
        for name in ["src/careerbrew/server.py", "tests/oracles/rust25.py"] {
            let bytes = std::fs::read(dir.join(name)).unwrap();
            record["sources"][name] = format!("{:x}", Sha256::digest(&bytes)).into();
        }
    }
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
        if mode == "naive" {
            // 10:00 in the fixture's Kathmandu zone is 04:15 UTC on both hosts.
            let row: Value = serde_json::from_str(&native["pm-draft-save"]).unwrap();
            let edit: Value =
                serde_json::from_str(row["files"]["day/pm-edits.jsonl"].as_str().unwrap()).unwrap();
            assert_eq!(edit["saved"], "2026-11-20T04:15:00+00:00");
        }
        let answers = capture(oracle.as_ref().unwrap_or(&native), scratch);
        let cases = record["cases"].as_object().unwrap();
        assert_eq!(
            answers.len(),
            if mode == "naive" {
                NAIVE_CASES.len()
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
    // Name every changed case at once, so one run shows them all.
    // The new values let a reviewed change be recorded from a hosted run.
    let changed: serde_json::Map<_, _> = cases
        .iter()
        .filter(|(id, row)| &expected["cases"][*id] != *row)
        .map(|(id, row)| (id.clone(), row.clone()))
        .collect();
    assert!(
        changed.is_empty(),
        "web cases changed, record again: {}",
        Value::from(changed)
    );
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

// The port belongs to this server from bind until drop, including panics.
struct Front(std::process::Child);

impl Drop for Front {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn check_versions(before: &str, repeated: &str, written: &str) {
    assert_eq!(before, repeated, "change token moved without a write");
    assert_ne!(repeated, written, "change token ignored a watched write");
}

#[test]
fn changes_track_a_write_but_not_a_second_read() {
    use std::io::{BufRead, BufReader};
    use std::time::Duration;
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path();
    let work = home.join("work");
    std::fs::create_dir(&work).unwrap();
    let token = "synthetic-web-probe";
    let mut front = Front(
        Command::new(web_bins().join("web-component"))
            .args(["serve", "--port", "0"])
            .env_clear()
            .env("HOME", home)
            .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(home))
            .env("CAREERBREW_SERVE_TOKEN", token)
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("TZ", std::env::var_os("TZ").unwrap_or_else(|| "UTC".into()))
            .env("PATH", home)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = front.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(BufReader::new(stdout).lines().next());
    });
    let line = rx
        .recv_timeout(Duration::from_secs(15))
        .expect("web startup timed out")
        .expect("web server exited")
        .unwrap();
    let port: u16 = line
        .split_once("http://127.0.0.1:")
        .unwrap()
        .1
        .split('/')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let read = || {
        let response = ureq::get(&format!("http://127.0.0.1:{port}/api/changes"))
            .set("X-Careerbrew-Token", token)
            .timeout(Duration::from_secs(5))
            .call()
            .unwrap();
        let body: Value = serde_json::from_str(&response.into_string().unwrap()).unwrap();
        body["version"].as_str().unwrap().to_owned()
    };
    let before = read();
    let repeated = read();
    std::fs::write(work.join("probe.txt"), "changed").unwrap();
    let written = read();
    check_versions(&before, &repeated, &written);
    assert_eq!(written, read());
}

#[test]
fn reject_constant_and_unstable_change_tokens() {
    for values in [("a", "a", "a"), ("a", "b", "c")] {
        assert!(std::panic::catch_unwind(|| check_versions(values.0, values.1, values.2)).is_err());
    }
}
