//! Python oracle and Rust component parity, with the value checks from tests/unit.
//!
//! `fixtures/component-parity.json` holds one entry per migration step: the
//! component binary, the synthetic environment, the markers that must stay
//! out of the output, and one row per value check: `[case, pointer, op, want]`.
//! A pointer is a JSON pointer. A `*` segment matches every array item or
//! every object value (in key order). A negative index counts from the end.
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const SPEC: &str = include_str!("fixtures/component-parity.json");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

/// Every match of `pointer`, and whether the pointer held a `*` segment.
/// None: the pointer names a missing key or index outside a `*` match.
fn resolve(value: &Value, pointer: &str) -> Option<(Vec<Value>, bool)> {
    let mut current = vec![value.clone()];
    let mut wild = false;
    for raw in pointer.split('/').skip(1) {
        let segment = raw.replace("~1", "/").replace("~0", "~");
        let mut next = Vec::new();
        for item in &current {
            match item {
                Value::Array(list) if segment == "*" => {
                    wild = true;
                    next.extend(list.iter().cloned());
                }
                Value::Object(map) if segment == "*" => {
                    wild = true;
                    let keys: BTreeSet<&String> = map.keys().collect();
                    next.extend(keys.into_iter().map(|key| map[key].clone()));
                }
                Value::Object(map) => match map.get(&segment) {
                    Some(found) => next.push(found.clone()),
                    None if wild => next.push(Value::Null),
                    None => return None,
                },
                Value::Array(list) => {
                    let index: i64 = segment.parse().ok()?;
                    let index = if index < 0 {
                        index + list.len() as i64
                    } else {
                        index
                    };
                    next.push(list.get(usize::try_from(index).ok()?)?.clone());
                }
                _ => return None,
            }
        }
        current = next;
    }
    Some((current, wild))
}

fn one(value: &Value, pointer: &str) -> Option<Value> {
    let (mut matches, wild) = resolve(value, pointer)?;
    Some(if wild {
        Value::Array(matches)
    } else {
        matches.pop()?
    })
}

/// Python truthiness, which the retired tests used.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(list) => !list.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn exits(got: &Value, nonzero_only: bool) -> Option<Value> {
    let zero = serde_json::json!({"int": "0"});
    let mut found = Map::new();
    for (name, row) in got.as_object()? {
        let Some(fields) = row.as_object() else {
            continue;
        };
        if nonzero_only {
            let exit = fields.get("exit")?;
            if *exit != zero {
                found.insert(name.clone(), exit.clone());
            }
        } else if let Some(exit) = fields.get("exit") {
            found.insert(name.clone(), exit.clone());
        }
    }
    Some(Value::Object(found))
}

/// Whether `got` passes `op`. None: the check does not fit the value, which fails the row.
fn holds(got: &Value, op: &str, want: &Value, case: &Value) -> Option<bool> {
    Some(match op {
        "eq" => got == want,
        "ne" => got != want,
        // Each path is given as its parts and joined here.
        "eq_paths" => {
            let paths: Option<Vec<Value>> = want
                .as_array()?
                .iter()
                .map(|parts| {
                    let parts: Option<Vec<&str>> =
                        parts.as_array()?.iter().map(Value::as_str).collect();
                    Some(Value::String(format!("/{}", parts?.join("/"))))
                })
                .collect();
            *got == Value::Array(paths?)
        }
        "same" => *got == one(case, want.as_str()?)?,
        "same_plus" => {
            let other = one(case, want[0].as_str()?)?;
            match (got.as_str(), other.as_str()) {
                (Some(text), Some(base)) => text == format!("{base}{}", want[1].as_str()?),
                _ => false,
            }
        }
        "contains" | "lacks" => {
            let found = match got {
                Value::String(text) => want.as_str().is_some_and(|part| text.contains(part)),
                Value::Array(list) => list.contains(want),
                Value::Object(map) => want.as_str().is_some_and(|key| map.contains_key(key)),
                _ => return None,
            };
            found == (op == "contains")
        }
        "starts" => got
            .as_str()
            .is_some_and(|text| text.starts_with(want.as_str().unwrap_or("\0"))),
        "ends" => got
            .as_str()
            .is_some_and(|text| text.ends_with(want.as_str().unwrap_or("\0"))),
        "truthy" => truthy(got),
        "falsy" => !truthy(got),
        "len" => {
            let size = match got {
                Value::String(text) => text.chars().count(),
                Value::Array(list) => list.len(),
                Value::Object(map) => map.len(),
                _ => return Some(false),
            };
            want.as_u64() == Some(size as u64)
        }
        "keys" => {
            let names: Option<BTreeSet<&str>> = match got {
                Value::Object(map) => Some(map.keys().map(String::as_str).collect()),
                Value::Array(list) => list.iter().map(Value::as_str).collect(),
                _ => return Some(false),
            };
            let wanted: Option<BTreeSet<&str>> =
                want.as_array()?.iter().map(Value::as_str).collect();
            names.is_some() && names == wanted
        }
        "prefix" => {
            let (list, head) = (got.as_array(), want.as_array()?);
            list.is_some_and(|list| list.len() >= head.len() && list[..head.len()] == head[..])
        }
        "in" => want.as_array()?.contains(got),
        "before" => {
            let place = |name: &Value| got.as_array()?.iter().position(|item| item == name);
            match (place(&want[0]), place(&want[1])) {
                (Some(first), Some(second)) => first < second,
                _ => false,
            }
        }
        "count" => got.as_str().is_some_and(|text| {
            Some(text.matches(want[0].as_str().unwrap_or("\0")).count() as u64) == want[1].as_u64()
        }),
        "sorted" => {
            let Some(mut names) = got
                .as_array()
                .and_then(|list| list.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
            else {
                return Some(false);
            };
            names.sort_unstable();
            let wanted: Option<Vec<&str>> = want.as_array()?.iter().map(Value::as_str).collect();
            Some(names) == wanted
        }
        "any_starts" => got.as_array().is_some_and(|list| {
            list.iter().any(|item| {
                item.as_str()
                    .is_some_and(|text| text.starts_with(want.as_str().unwrap_or("\0")))
            })
        }),
        "pluck_if" => {
            let (flag, field) = (want["if"].as_str()?, want["get"].as_str()?);
            let mut picked = Vec::new();
            for row in got.as_array()? {
                let fields = row.as_object()?;
                if fields.get(flag).is_some_and(truthy) {
                    picked.push(fields.get(field)?.clone());
                }
            }
            Value::Array(picked) == want["eq"]
        }
        "exits" => exits(got, false)? == *want,
        "nonzero_exits" => exits(got, true)? == *want,
        "any_of" => want.as_array()?.iter().any(|group| {
            group.as_array().is_some_and(|rows| {
                rows.iter()
                    .all(|row| match (row[0].as_str(), row[1].as_str()) {
                        (Some(pointer), Some(inner)) => check(case, pointer, inner, &row[2]),
                        _ => false,
                    })
            })
        }),
        _ => panic!("unknown check {op}"),
    })
}

/// One row: `op` on the value at `pointer`, or `all:`, `any:` or `none:` plus an op over `*` matches.
fn check(case: &Value, pointer: &str, op: &str, want: &Value) -> bool {
    let Some((matches, wild)) = resolve(case, pointer) else {
        return false;
    };
    if let Some((quantifier, inner)) = op.split_once(':') {
        assert!(wild, "{pointer} needs a * segment for {op}");
        let hits: Option<Vec<bool>> = matches
            .iter()
            .map(|item| holds(item, inner, want, case))
            .collect();
        let Some(hits) = hits else {
            return false;
        };
        return match quantifier {
            "all" => hits.iter().all(|hit| *hit),
            "any" => hits.iter().any(|hit| *hit),
            "none" => !hits.iter().any(|hit| *hit),
            _ => panic!("unknown quantifier in {op}"),
        };
    }
    let got = if wild {
        Value::Array(matches)
    } else {
        matches.into_iter().next().unwrap()
    };
    holds(&got, op, want, case) == Some(true)
}

/// Runs a command with a time limit. Output goes to files, so a full pipe cannot block the child.
fn run(command: &mut Command, seconds: u64, scratch: &Path) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    let (out, err) = (scratch.join("stdout"), scratch.join("stderr"));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(fs::File::create(&out).unwrap())
        .stderr(fs::File::create(&err).unwrap())
        .spawn()
        .unwrap();
    let Some(status) = child.wait_timeout(Duration::from_secs(seconds)).unwrap() else {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("no exit within {seconds} s");
    };
    (
        status.code(),
        fs::read(out).unwrap(),
        fs::read(err).unwrap(),
    )
}

fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, found);
        } else if path.is_file() {
            found.push(path);
        }
    }
}

/// Every file a run left under its data folder (sealed files by kind, plain files by text),
/// and every line of its write logs with the run's own folder hidden.
fn written(home: &Path) -> (BTreeMap<String, String>, Vec<String>) {
    let data = home.join("data");
    let mut paths = Vec::new();
    files(&data, &mut paths);
    paths.sort();
    let (mut tree, mut operations) = (BTreeMap::new(), Vec::new());
    for path in paths {
        let raw = fs::read(&path).unwrap();
        if path.file_name().is_some_and(|name| name == "writes.log") {
            let text = String::from_utf8(raw).unwrap();
            operations.extend(
                text.lines()
                    .map(|line| line.replace(home.to_str().unwrap(), "<root>")),
            );
            continue;
        }
        let name = path
            .strip_prefix(&data)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let kind = if name.ends_with("keys/backup.key") {
            "key".to_string()
        } else if raw.starts_with(b"CBV1\n") {
            "sealed".to_string()
        } else {
            String::from_utf8(raw).unwrap()
        };
        tree.insert(name, kind);
    }
    (tree, operations)
}

fn holds_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn parity(step: &str) {
    let all: Value = serde_json::from_str(SPEC).unwrap();
    let spec = &all[step];
    assert!(spec.is_object(), "no entry for {step}");
    let text = |key: &str| spec[key].as_str().unwrap().to_string();
    let flag = |key: &str, default: bool| spec.get(key).map_or(default, |v| v.as_bool().unwrap());
    let names = |key: &str| -> Vec<&str> {
        spec[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect()
    };

    let mut build = Command::new("cargo");
    build.args(["build", "--locked"]);
    if flag("offline", false) {
        build.arg("--offline");
    }
    let built = build
        .args(["-p", &text("package"), "--bin", &text("bin")])
        .current_dir(root())
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{step}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let candidate = root().join("target/debug").join(text("bin"));
    let python = root().join(".venv/bin/python");
    let wanted: BTreeSet<&str> = names("cases").into_iter().collect();

    // No leading dot in the folder name: the checks were recorded under a plain name.
    let scratch = tempfile::Builder::new()
        .prefix("component-parity-")
        .tempdir()
        .unwrap();
    let (mut answers, mut trees) = (Vec::new(), Vec::new());
    for engine in ["python", "rust"] {
        let home = scratch.path().join(engine);
        fs::create_dir_all(home.join("data")).unwrap();
        if flag("make_home", false) {
            fs::create_dir(home.join("home")).unwrap();
        }
        let mut command = if engine == "python" {
            let mut oracle = Command::new(&python);
            oracle.args(["-I", "-B"]).arg(root().join(text("oracle")));
            oracle
        } else {
            Command::new(&candidate)
        };
        command
            .arg("--all")
            .current_dir(root())
            .env_clear()
            .env("HOME", home.join("home"))
            .env("CAREERBREW_HOME", home.join("data"))
            .env("TZ", "UTC")
            .env("PATH", std::env::var_os("PATH").unwrap_or_default());
        for (key, value) in spec["env"].as_object().unwrap() {
            let value = value
                .as_str()
                .unwrap()
                .replace("<root>", home.to_str().unwrap())
                .replace("<python>", python.to_str().unwrap())
                .replace("<repo>", root().to_str().unwrap());
            command.env(key, value);
        }
        let logs = scratch.path().join(format!("{engine}-output"));
        fs::create_dir(&logs).unwrap();
        let (code, stdout, stderr) = run(&mut command, spec["timeout"].as_u64().unwrap(), &logs);
        assert_eq!(
            code,
            Some(0),
            "{step} {engine}: {}",
            String::from_utf8_lossy(&stderr)
        );
        for marker in names("markers") {
            let leaked =
                holds_bytes(&stdout, marker.as_bytes()) || holds_bytes(&stderr, marker.as_bytes());
            assert!(!leaked, "{step} {engine}: the output holds {marker}");
        }

        let report: Value = serde_json::from_slice(&stdout).unwrap();
        let cases = report["cases"].as_array().unwrap();
        let ids: Vec<&str> = cases
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        let seen: BTreeSet<&str> = ids.iter().copied().collect();
        if flag("unique", true) {
            assert_eq!(ids.len(), seen.len(), "{step} {engine}: a case id repeats");
        }
        assert_eq!(seen, wanted, "{step} {engine}");
        if flag("no_error", false) {
            for row in cases {
                assert!(
                    row["result"].get("error").is_none(),
                    "{step} {engine}: {} reports an error",
                    row["id"]
                );
            }
        }

        let mut failed = Vec::new();
        for row in spec["checks"].as_array().unwrap() {
            let (case, pointer, op) = (
                row[0].as_str().unwrap(),
                row[1].as_str().unwrap(),
                row[2].as_str().unwrap(),
            );
            let result = &cases.iter().find(|item| item["id"] == case).unwrap()["result"];
            if !check(result, pointer, op, &row[3]) {
                let got = one(result, pointer).map_or("missing".to_string(), |v| v.to_string());
                failed.push(format!(
                    "{case} {pointer} {op} {}\n  got {:.400}",
                    row[3], got
                ));
            }
        }
        assert!(
            failed.is_empty(),
            "{step} {engine}: {} failed checks\n{}",
            failed.len(),
            failed.join("\n")
        );

        let mut answer = String::from_utf8(stdout).unwrap();
        if flag("normalize", false) {
            // Keep byte-level parity, excluding only this run's own folder.
            let resolved = home.canonicalize().unwrap();
            answer = answer
                .replace(home.to_str().unwrap(), "<owned>")
                .replace(resolved.to_str().unwrap(), "<owned>");
        }
        answers.push(answer);
        if flag("trees", false) {
            trees.push(written(&home));
        }
    }
    assert!(
        answers[0] == answers[1],
        "{step}: the Python and Rust reports differ"
    );
    if flag("trees", false) {
        assert_eq!(trees[0].0, trees[1].0, "{step}: the files left differ");
        assert_eq!(trees[0].1, trees[1].1, "{step}: the write logs differ");
        assert!(!trees[0].1.is_empty(), "{step}: no write was logged");
    }
}

#[test]
fn the_check_engine_agrees_with_its_recorded_verdicts() {
    let all: Value = serde_json::from_str(SPEC).unwrap();
    let table = &all["self-test"];
    let rows = table["rows"].as_array().unwrap();
    assert!(rows.len() >= 60);
    let (mut passes, mut fails) = (0, 0);
    for row in rows {
        let (pointer, op, expected) = (
            row[0].as_str().unwrap(),
            row[1].as_str().unwrap(),
            row[3].as_bool().unwrap(),
        );
        assert_eq!(
            check(&table["value"], pointer, op, &row[2]),
            expected,
            "{pointer} {op} {}",
            row[2]
        );
        if expected {
            passes += 1;
        } else {
            fails += 1;
        }
    }
    assert!(
        passes >= 25 && fails >= 25,
        "{passes} passes, {fails} fails"
    );
}

#[test]
fn rust_06_archive_and_sync_match_python() {
    parity("rust06");
}

#[test]
fn rust_07_plugin_machine_and_account_match_python() {
    parity("rust07");
}

#[test]
fn rust_08_http_sources_calendar_and_mail_match_python() {
    parity("rust08");
}

#[test]
fn rust_09_projects_priorities_and_promises_match_python() {
    parity("rust09");
}

#[test]
fn rust_10_sessions_claims_and_drafts_match_python() {
    parity("rust10");
}

#[test]
fn rust_11_import_identity_and_memory_sync_match_python() {
    parity("rust11");
}

#[test]
fn rust_12_learning_replay_and_tours_match_python() {
    parity("rust12");
}

#[test]
fn rust_13_feed_and_transcripts_match_python() {
    parity("rust13");
}

#[test]
fn rust_15_workday_records_and_stages_match_python() {
    parity("rust15");
}

#[test]
fn rust_18_evidence_promotion_and_ladder_match_python() {
    parity("rust18");
}
