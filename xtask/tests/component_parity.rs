//! Python oracle and Rust component parity, with the value checks from tests/unit.
//!
//! `fixtures/component-parity.json` holds one entry per migration step: the
//! component binary, the synthetic environment, the markers that must stay
//! out of the output, and one row per value check: `[case, pointer, op, want]`.
//! A pointer is a JSON pointer. A `*` segment matches every array item or
//! every object value (in key order). A negative index counts from the end.
//! A `?field=text` segment picks the first array item whose field holds that text.
#[path = "../src/replay/calendar_goal.rs"]
mod calendar_goal;
use regex::Regex;
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const SPEC: &str = include_str!("fixtures/component-parity.json");

/// The empty lock files that Rust keeps in a data root while it publishes.
const PUBLICATION_LOCKS: [&str; 4] = [
    careerbrew_vault::lock::MODE_LOCK,
    "work/.events.jsonl.lock",
    "work/feed/.events.jsonl.lock",
    "work/agents/.events.jsonl.lock",
];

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
                Value::Array(list) if segment.starts_with('?') => {
                    let (field, wanted) = segment[1..].split_once('=')?;
                    let holds =
                        |item: &&Value| item.get(field).and_then(Value::as_str) == Some(wanted);
                    next.push(list.iter().find(holds)?.clone());
                }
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
        // The list at the other pointer, with one field taken out of each item.
        "same_minus_key" => {
            let (other, key) = (one(case, want[0].as_str()?)?, want[1].as_str()?);
            let trimmed: Option<Vec<Value>> = other
                .as_array()?
                .iter()
                .map(|item| {
                    let mut fields = item.as_object()?.clone();
                    fields.remove(key);
                    Some(Value::Object(fields))
                })
                .collect();
            *got == Value::Array(trimmed?)
        }
        "tally" => {
            let hits = got.as_array()?.iter().filter(|item| **item == want[0]);
            Some(hits.count() as u64) == want[1].as_u64()
        }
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
        "distinct_min" => {
            let unique: BTreeSet<String> = got.as_array()?.iter().map(Value::to_string).collect();
            want.as_u64()
                .is_some_and(|least| unique.len() as u64 >= least)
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
        // Intentional difference (#3234). Rust adds these empty lock files.
        if raw.is_empty()
            && !path.is_symlink()
            && PUBLICATION_LOCKS.iter().any(|lock| path.ends_with(lock))
        {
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

/// Every plain file under `dir`. A symlink is not followed and not listed.
fn plain_files(dir: &Path, found: &mut Vec<PathBuf>) {
    // A folder that cannot be listed is skipped, as the retired Python scan did.
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let kind = fs::symlink_metadata(&path).unwrap().file_type();
        if kind.is_dir() {
            plain_files(&path, found);
        } else if kind.is_file() {
            found.push(path);
        }
    }
}

fn holds_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Python's `"error" in result`, which the retired tests used.
fn mentions_error(result: &Value) -> bool {
    match result {
        Value::Object(map) => map.contains_key("error"),
        Value::Array(list) => list.iter().any(|item| item == "error"),
        Value::String(text) => text.contains("error"),
        _ => false,
    }
}

/// Hides the two fields that hold an id made new on each run. Every other field stays.
fn mask_ids(text: &str) -> String {
    let field = Regex::new(r#"("(?:incarnation_id|launch_claim)":\s*")[^"]*(")"#).unwrap();
    field
        .replace_all(text, "${1}<generated-id>${2}")
        .into_owned()
}

/// The text of a `{"float": text}` leaf. An object with any other field is not a leaf.
fn float_leaf(value: &Value) -> Option<&Value> {
    let fields = value.as_object()?;
    if fields.len() == 1 {
        fields.get("float")
    } else {
        None
    }
}

fn count_floats(value: &Value) -> usize {
    match value {
        _ if float_leaf(value).is_some() => 1,
        Value::Object(map) => map.values().map(count_floats).sum(),
        Value::Array(list) => list.iter().map(count_floats).sum(),
        _ => 0,
    }
}

/// Typed equality of two reports. Only two float leaves may differ, and only within
/// `limits` (absolute, relative). `floats` collects the path of each compared leaf.
fn same(
    actual: &Value,
    expected: &Value,
    path: &str,
    limits: (f64, f64),
    floats: &mut Vec<String>,
) -> Result<(), String> {
    if let Some(right) = float_leaf(expected) {
        let number = |value: &Value| {
            let parsed: Option<f64> = value.as_str()?.parse().ok();
            parsed.filter(|number| number.is_finite())
        };
        let left = float_leaf(actual).ok_or_else(|| format!("{path}: not a float"))?;
        let (Some(left), Some(right)) = (number(left), number(right)) else {
            return Err(format!("{path}: not a finite float"));
        };
        let allowed = (limits.1 * left.abs().max(right.abs())).max(limits.0);
        if (left - right).abs() > allowed {
            return Err(format!("{path}: {left} is not close to {right}"));
        }
        floats.push(path.to_string());
        return Ok(());
    }
    match (actual, expected) {
        (Value::Object(left), Value::Object(right)) => {
            let names = |map: &Map<String, Value>| map.keys().cloned().collect::<BTreeSet<_>>();
            if names(left) != names(right) {
                return Err(format!("{path}: the field names differ"));
            }
            for (key, want) in right {
                same(&left[key], want, &format!("{path}.{key}"), limits, floats)?;
            }
            Ok(())
        }
        (Value::Array(left), Value::Array(right)) => {
            if left.len() != right.len() {
                return Err(format!("{path}: the lengths differ"));
            }
            for (index, (got, want)) in left.iter().zip(right).enumerate() {
                same(got, want, &format!("{path}[{index}]"), limits, floats)?;
            }
            Ok(())
        }
        _ if actual == expected => Ok(()),
        _ => Err(format!("{path}: {actual} is not {expected}")),
    }
}

/// One entry of the fixture, with the paths its runs need.
struct Step<'a> {
    name: &'a str,
    spec: &'a Value,
    bins: PathBuf,
    python: PathBuf,
}

impl Step<'_> {
    fn text(&self, key: &str) -> String {
        self.spec[key].as_str().unwrap().to_string()
    }

    fn flag(&self, key: &str) -> bool {
        self.spec.get(key).is_some_and(|v| v.as_bool().unwrap())
    }

    fn names(&self, key: &str) -> Vec<&str> {
        let list = self.spec.get(key).and_then(Value::as_array);
        list.into_iter()
            .flatten()
            .map(|v| v.as_str().unwrap())
            .collect()
    }

    /// The command line of one engine, with its own synthetic folder and environment.
    fn command(
        &self,
        engine: &str,
        home: &Path,
        args: &[&str],
        plant: Option<&Map<String, Value>>,
    ) -> Command {
        fs::create_dir_all(home.join("data")).unwrap();
        for name in self.names("dirs") {
            fs::create_dir(home.join(name)).unwrap();
        }
        if self.flag("private_data") {
            fs::set_permissions(home.join("data"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let checkout = if engine == "python" {
            std::env::var_os("CB_COMPONENT_RECORD")
                .map(PathBuf::from)
                .unwrap_or_else(|| root().to_owned())
        } else {
            root().to_owned()
        };
        let runner = home.join("checks/runner");
        let mut command = if engine == "python" {
            let mut oracle = Command::new(&self.python);
            oracle
                .args(["-I", "-B"])
                .arg(checkout.join(self.text("oracle")));
            oracle
        } else {
            Command::new(self.bins.join(self.text("bin")))
        };
        command
            .args(args)
            .current_dir(&checkout)
            .env_clear()
            .env("HOME", home.join("home"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(home.join("data")),
            );
        if !self.flag("bare") {
            command
                .env("TZ", "UTC")
                .env("PATH", std::env::var_os("PATH").unwrap_or_default());
        }
        let fields = self.spec["env"].as_object().unwrap().iter();
        for (key, value) in fields.chain(plant.into_iter().flatten()) {
            let value = value
                .as_str()
                .unwrap()
                .replace("<root>", home.to_str().unwrap())
                .replace("<python>", runner.to_str().unwrap())
                .replace("<repo>", checkout.to_str().unwrap())
                .replace("<bins>", self.bins.to_str().unwrap());
            command.env(key, value);
        }
        command
    }

    /// Runs one engine. Returns its output after the exit code and marker checks.
    fn launch(
        &self,
        engine: &str,
        home: &Path,
        args: &[&str],
        plant: Option<&Map<String, Value>>,
    ) -> Vec<u8> {
        let step = self.name;
        let mut command = self.command(engine, home, args, plant);
        let mut logs = home.as_os_str().to_owned();
        logs.push("-output");
        let logs = PathBuf::from(logs);
        fs::create_dir(&logs).unwrap();
        let seconds = self.spec["timeout"].as_u64().unwrap();
        let (code, stdout, stderr) = run(&mut command, seconds, &logs);
        assert_eq!(
            code,
            Some(0),
            "{step} {engine}: {}",
            String::from_utf8_lossy(&stderr)
        );
        for marker in self.names("markers") {
            let leaked =
                holds_bytes(&stdout, marker.as_bytes()) || holds_bytes(&stderr, marker.as_bytes());
            assert!(!leaked, "{step} {engine}: the output holds {marker}");
        }
        // No file that the run left in plain text may hold one of these values.
        let mut left = Vec::new();
        if self.spec.get("tree_markers").is_some() {
            plain_files(home, &mut left);
        }
        for path in left {
            let raw = fs::read(&path).unwrap();
            if path.file_name().is_some_and(|name| name == "backup.key")
                || raw.starts_with(b"CBV1\n")
            {
                continue;
            }
            for marker in self.names("tree_markers") {
                assert!(
                    !holds_bytes(&raw, marker.as_bytes()),
                    "{step} {engine}: {} holds {marker}",
                    path.display()
                );
            }
        }
        stdout
    }

    /// Runs with arguments the component must refuse: the exit code and the output are fixed.
    fn refusals(&self, scratch: &Path) {
        let rows = self.spec.get("refusals").and_then(Value::as_array);
        for (index, row) in rows.into_iter().flatten().enumerate() {
            let home = scratch.join(format!("refusal-{index}"));
            let args: Vec<&str> = row["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap())
                .collect();
            let mut command = self.command("rust", &home, &args, None);
            let logs = scratch.join(format!("refusal-{index}-output"));
            fs::create_dir(&logs).unwrap();
            let (code, stdout, _) = run(&mut command, 60, &logs);
            let name = self.name;
            assert_eq!(
                code.map(i64::from),
                row["code"].as_i64(),
                "{name}: {args:?}"
            );
            let stdout = String::from_utf8(stdout).ok();
            assert_eq!(
                stdout.as_deref(),
                row["stdout"].as_str(),
                "{name}: {args:?}"
            );
        }
    }
}

#[path = "support/component_replay.rs"]
mod component_replay;
#[path = "../src/replay/promo_labels.rs"]
mod promo_labels;
#[path = "../src/replay/question_hours.rs"]
mod question_hours;

const PIN: &str = "f4a32505a46f3b1a1fc359944996f9b5dc238c23";
const RECORDS: &str = "xtask/tests/fixtures/oracle/components.json";
const RECORDED: &[&str] = &[
    "rust05", "rust06", "rust07", "rust08", "rust09", "rust10", "rust11", "rust12", "rust13",
    "rust14", "rust15", "rust16", "rust17", "rust18", "rust20", "rust21", "rust22", "rust23",
    "rust24",
];

fn digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

// File markers and individual checks still run on the actual output.
fn observation(spec: &Value, args: &[&str], text: &str) -> Value {
    serde_json::json!({
        "start": digest(&serde_json::json!([spec, args]).to_string()),
        "code": 0,
        "stdout": component_replay::report_digest(spec["bin"].as_str(), text)
    })
}

// Keep float positions in the report digest. Store only the typed float
// leaves separately so the original tolerance test can compare them.
fn split_floats(value: &mut Value, leaves: &mut Vec<Value>) {
    if float_leaf(value).is_some() {
        leaves.push(std::mem::replace(value, serde_json::json!({"float": null})));
        return;
    }
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| split_floats(item, leaves)),
        Value::Object(map) => map.values_mut().for_each(|item| split_floats(item, leaves)),
        _ => {}
    }
}

fn check_numbers(actual: &Value, expected: &Value, limits: &Value, step: &str) {
    let limit = |key: &str| limits[key].as_f64().unwrap();
    let mut floats = Vec::new();
    let compared = same(
        actual,
        expected,
        "report",
        (limit("abs"), limit("rel")),
        &mut floats,
    );
    assert_eq!(compared, Ok(()), "{step}: the reports differ");
    assert!(
        floats.len() as f64 >= limit("min"),
        "{step}: only {} float leaves were compared",
        floats.len()
    );
}

type Writes = (BTreeMap<String, String>, Vec<String>);

fn component_record(spec: &Value, args: &[&str], text: &str, writes: Option<&Writes>) -> Value {
    let mut output = observation(spec, args, text);
    if spec.get("floats").is_some() {
        let mut report: Value = serde_json::from_str(text).unwrap();
        report.sort_all_objects();
        let mut leaves = Vec::new();
        split_floats(&mut report, &mut leaves);
        output["stdout"] = digest(&report.to_string()).into();
        output["floats"] = Value::Array(leaves);
    }
    if let Some(files) = writes {
        assert!(!files.1.is_empty(), "no write was logged");
        output["writes"] = digest(&serde_json::to_string(files).unwrap()).into();
    }
    output
}

/// The recorded wording of the one public card file of `rust20`. Since #3 the
/// file holds no link to a private card and names the version `explainer`. Any
/// other change stays and fails the comparison.
fn card_with_private_link(answer: &str) -> String {
    answer.replace(
        r"\n  explainer: ",
        r"\n  match:\n  - e921e37129ab\n  prompt: ",
    )
}

fn check_component(mut expected: Value, mut actual: Value, spec: &Value, step: &str) {
    if let Some(limits) = spec.get("floats") {
        check_numbers(
            &actual["floats"].take(),
            &expected["floats"].take(),
            limits,
            step,
        );
    }
    compare_record(&expected, &actual, step);
}

fn compare_record(expected: &Value, actual: &Value, step: &str) {
    assert_eq!(
        expected["start"], actual["start"],
        "{step}: stale input, record again"
    );
    assert_eq!(expected, actual, "{step}: changed component output");
}

#[test]
fn recorded_component_pins_match() {
    let script = include_str!("../../scripts/component-oracle.sh");
    let pin = format!("pin={PIN}");
    assert!(script
        .lines()
        .filter(|line| line.starts_with("pin="))
        .eq([pin.as_str()]));
}

#[test]
fn recorded_component_rejects_drift() {
    let spec = serde_json::json!({"env":{"TZ":"UTC"}});
    let expected = observation(&spec, &["--all"], "a");
    for fault in [
        observation(&spec, &["--case"], "a"),
        observation(&spec, &["--all"], "b"),
    ] {
        assert!(std::panic::catch_unwind(|| compare_record(&expected, &fault, "planted")).is_err());
    }
}

#[test]
fn recorded_component_checks_float_positions_and_tolerance() {
    let spec = serde_json::json!({"floats":{"abs":0.00001,"rel":0.000001,"min":1}});
    let record = |text| component_record(&spec, &[], text, None);
    let compare =
        |text| check_component(record(r#"[{"float":"1"},0]"#), record(text), &spec, "plant");
    compare(r#"[{"float":"1.000001"},0]"#);
    for fault in [
        r#"[{"float":"2"},0]"#,
        r#"[0,{"float":"1"}]"#,
        "[0,0]",
        r#"[{"float":"1"},1]"#,
    ] {
        assert!(std::panic::catch_unwind(|| compare(fault)).is_err());
    }
}

#[test]
fn recorded_component_checks_files_and_write_order() {
    let record = |content: &str, order: [&str; 2]| {
        let files = BTreeMap::from([("file".to_owned(), content.to_owned())]);
        let log = order.into_iter().map(str::to_owned).collect();
        component_record(&Value::Null, &[], "{}", Some(&(files, log)))
    };
    let expected = record("a", ["first", "second"]);
    for fault in [
        record("b", ["first", "second"]),
        record("a", ["second", "first"]),
    ] {
        assert!(std::panic::catch_unwind(|| compare_record(&expected, &fault, "plant")).is_err());
    }
}

fn component_answer(step: &str) -> Value {
    let suite: Value = serde_json::from_slice(&fs::read(root().join(RECORDS)).unwrap()).unwrap();
    assert_eq!(suite["revision"], PIN);
    let cases = suite["cases"].as_object().unwrap();
    assert!(
        cases
            .keys()
            .map(String::as_str)
            .eq(RECORDED.iter().copied()),
        "missing or unused component record"
    );
    cases[step].clone()
}

fn parity(step: &str) {
    let all: Value = serde_json::from_str(SPEC).unwrap();
    let spec = &all[step];
    assert!(spec.is_object(), "no entry for {step}");
    let reference = std::env::var_os("CB_COMPONENT_RECORD").map(PathBuf::from);
    let prebuilt = std::env::var_os("CB_COMPONENT_BINS").map(PathBuf::from);
    let recorded = RECORDED.contains(&step);
    let replay = recorded && reference.is_none();
    let entry = Step {
        name: step,
        spec,
        bins: prebuilt
            .clone()
            .unwrap_or_else(|| root().join("target/debug")),
        python: reference
            .as_deref()
            .unwrap_or_else(|| root())
            .join(".venv/bin/python"),
    };

    if prebuilt.is_none() {
        let mut build = Command::new("cargo");
        build.args(["build", "--locked"]);
        if entry.flag("offline") {
            build.arg("--offline");
        }
        build.args(["-p", &entry.text("package")]);
        if entry.flag("bins") {
            build.arg("--bins");
        } else {
            build.args(["--bin", &entry.text("bin")]);
        }
        let built = build.current_dir(root()).output().unwrap();
        assert!(
            built.status.success(),
            "{step}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
    }
    let listed = entry.names("cases");
    let wanted: BTreeSet<&str> = listed.iter().copied().collect();

    // No leading dot in the folder name: the checks were recorded under a plain name.
    let scratch = tempfile::Builder::new()
        .prefix("component-parity-")
        .tempdir()
        .unwrap();
    let (mut answers, mut reports, mut trees) = (Vec::new(), Vec::new(), Vec::new());
    // rust07 supplies a fixed MCP server map to both engines. Linux uses
    // the same rows as macOS because neither side discovers host configs.
    // rust14 sets the Darwin platform hook on both engines and supplies a
    // fake notifier. Linux must record the same synthetic osascript call.
    if recorded {
        assert!(spec.get("engines").is_none(), "{step} needs both engines");
    }
    let engines = match entry.names("engines") {
        _ if replay => vec!["rust"],
        only if !only.is_empty() => only,
        _ => vec!["python", "rust"],
    };
    let args = match entry.names("args") {
        given if !given.is_empty() => given,
        _ => vec!["--all"],
    };
    for engine in engines.iter().copied() {
        let home = scratch.path().join(engine);
        if step == "rust12" {
            component_replay::prepare(&home, &entry.python, replay);
        }
        let started = chrono::Utc::now();
        let stdout = entry.launch(engine, &home, &args, None);
        // Byte-level parity stays; only this run's own folder is hidden.
        let resolved = home.canonicalize().unwrap();
        let owned = |text: &str| {
            text.replace(resolved.to_str().unwrap(), "<owned>")
                .replace(home.to_str().unwrap(), "<owned>")
        };
        let mut answer = String::from_utf8(stdout).unwrap();
        if entry.flag("parse_normalized") {
            answer = owned(&answer);
        }

        if step == "rust14" && engine == "rust" {
            answer = calendar_goal::recorded(&answer).unwrap();
        }
        let report: Value = serde_json::from_str(&answer).unwrap();
        let cases = report["cases"].as_array().unwrap();
        let ids: Vec<&str> = cases
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        let seen: BTreeSet<&str> = ids.iter().copied().collect();
        if entry.flag("ordered") {
            assert_eq!(ids, listed, "{step} {engine}");
        } else if spec.get("unique").is_none_or(|v| v.as_bool().unwrap()) {
            assert_eq!(ids.len(), seen.len(), "{step} {engine}: a case id repeats");
        }
        if entry.flag("subset") {
            let missing: Vec<&&str> = wanted.difference(&seen).collect();
            assert!(missing.is_empty(), "{step} {engine}: no case {missing:?}");
        } else {
            assert_eq!(seen, wanted, "{step} {engine}");
        }
        let counts = spec.get("id_counts").and_then(Value::as_array);
        for pair in counts.into_iter().flatten() {
            let prefix = pair[0].as_str().unwrap();
            let count = ids.iter().filter(|id| id.starts_with(prefix)).count();
            assert_eq!(
                Some(count as u64),
                pair[1].as_u64(),
                "{step} {engine}: case ids that start with {prefix}"
            );
        }
        if entry.flag("no_error") {
            for row in cases {
                assert!(
                    !mentions_error(&row["result"]),
                    "{step} {engine}: {} reports an error",
                    row["id"]
                );
            }
        }
        if let Some(count) = spec.get("float_count") {
            assert_eq!(
                Some(count_floats(&report) as u64),
                count.as_u64(),
                "{step} {engine}: float leaves"
            );
        }

        let mut failed = Vec::new();
        for row in spec["checks"].as_array().unwrap() {
            let (case, pointer, op) = (
                row[0].as_str().unwrap(),
                row[1].as_str().unwrap(),
                row[2].as_str().unwrap(),
            );
            let found = cases.iter().find(|item| item["id"] == case).unwrap();
            // `rows`: a check reads the whole case row, not only its result.
            let result = if entry.flag("rows") {
                found
            } else {
                &found["result"]
            };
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

        if entry.flag("normalize") {
            answer = owned(&answer);
        }
        if entry.flag("mask_ids") {
            answer = mask_ids(&answer);
        }
        if step == "rust24" {
            answer = component_replay::portable_report(&answer, &report);
        }
        if step == "rust11" {
            answer = component_replay::memory(&answer, started, chrono::Utc::now());
        }
        if step == "rust12" && engine == "rust" {
            // Intentional difference (#3349). The deploy pretest asks the
            // only question in its deck, at apply. Python called it understand.
            let schedule = cases
                .iter()
                .find(|row| row["id"] == "learning-schedule")
                .unwrap();
            let deploy = &schedule["result"]["steps"][1];
            assert_eq!(deploy["concept"], "deploy");
            assert_eq!(deploy["level"], "apply");
            let actual = serde_json::to_string(deploy).unwrap();
            assert!(answer.contains(&actual));
            answer = answer.replace(&actual, &actual.replace("apply", "understand"));
        }
        if step == "rust15" && engine == "rust" {
            let recorded = question_hours::recorded(&answer);
            assert_ne!(recorded, answer, "missing scheduled session question");
            answer = recorded;
        }
        if step == "rust20" {
            answer = card_with_private_link(&answer);
        }
        if step == "rust18" {
            // The document is a JSON string here, so its line ends are escaped.
            answer = promo_labels::recorded_wording(&answer, r"\n");
        }
        answers.push(answer);
        if entry.flag("trees") {
            let mut tree = written(&home);
            // Only rust18 writes this document (#5).
            for (name, text) in &mut tree.0 {
                if name.ends_with("/out/promo-generic-swe-senior.md") {
                    *text = promo_labels::recorded_wording(text, "\n");
                }
            }
            trees.push(tree);
        }
        reports.push(report);
    }
    entry.refusals(scratch.path());
    if replay {
        let mut actual = component_record(spec, &args, &answers[0], trees.first());
        if step == "rust12" {
            actual["pytest"] = component_replay::calls(&scratch.path().join("rust"));
        }
        check_component(component_answer(step), actual, spec, step);
        if let Some(used) = std::env::var_os("CB_COMPONENT_USED") {
            fs::write(PathBuf::from(used).join(step), []).unwrap();
        }
    } else {
        if engines.len() == 1 {
            return;
        }
        if let Some(limits) = spec.get("floats") {
            check_numbers(&reports[1], &reports[0], limits, step);
        } else {
            assert!(
                answers[0] == answers[1],
                "{step}: the Python and Rust reports differ"
            );
        }
        if entry.flag("trees") {
            assert_eq!(trees[0].0, trees[1].0, "{step}: the files left differ");
            assert_eq!(trees[0].1, trees[1].1, "{step}: the write logs differ");
            assert!(!trees[0].1.is_empty(), "{step}: no write was logged");
        }
        if recorded {
            let dir = reference.unwrap();
            let mut output = component_record(spec, &args, &answers[0], trees.first());
            if step == "rust12" {
                output["pytest"] = component_replay::calls(&scratch.path().join("python"));
                assert_eq!(
                    output["pytest"],
                    component_replay::calls(&scratch.path().join("rust"))
                );
            }
            fs::write(
                dir.join(format!("answers/{step}.json")),
                serde_json::to_vec(&output).unwrap(),
            )
            .unwrap();
        }
    }
    // A planted defect in the Rust component must change the answer of its case.
    let plants = spec.get("plants").and_then(Value::as_array);
    for (index, plant) in plants.into_iter().flatten().enumerate() {
        let case = plant["case"].as_str().unwrap();
        let answer = |engine: &str, kind: &str, env: Option<&Map<String, Value>>| {
            let home = scratch.path().join(format!("plant-{index}-{kind}"));
            let stdout = entry.launch(engine, &home, &["--case", case], env);
            let report: Value = serde_json::from_slice(&stdout).unwrap();
            let rows = report["cases"].as_array().unwrap();
            rows.iter().find(|row| row["id"] == case).unwrap()["result"].clone()
        };
        let honest = match plant["honest"].as_str().unwrap() {
            // During replay the full native report has already matched
            // the saved Python answer. Verify the standalone case too
            // while recording, before using its full-report equivalent.
            mode @ ("python-all" | "python") => {
                let rows = reports[0]["cases"].as_array().unwrap();
                let result = &rows.iter().find(|row| row["id"] == case).unwrap()["result"];
                if mode == "python" && !replay {
                    assert_eq!(
                        &answer("python", "honest", None),
                        result,
                        "{step}: standalone {case}"
                    );
                }
                result.clone()
            }
            engine => answer(engine, "honest", None),
        };
        let planted = answer("rust", "planted", plant["env"].as_object());
        assert_ne!(
            honest, planted,
            "{step}: the plant {} changes nothing in {case}",
            plant["env"]
        );
        for row in plant["checks"].as_array().unwrap() {
            let (pointer, op) = (row[0].as_str().unwrap(), row[1].as_str().unwrap());
            assert!(
                check(&planted, pointer, op, &row[2]),
                "{step}: planted {case} {pointer} {op} {}",
                row[2]
            );
        }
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
fn only_generated_identity_fields_are_masked() {
    let (task, generated, long_hash) = ("a".repeat(32), "b".repeat(32), "c".repeat(64));
    let answer = mask_ids(&format!(
        r#"{{"task":"{task}","incarnation_id":"{generated}","launch_claim": "{generated}","hash":"{long_hash}"}}"#
    ));
    assert!(answer.contains(&task) && answer.contains(&long_hash));
    assert!(!answer.contains(&generated));
    assert!(answer.contains(r#""incarnation_id":"<generated-id>""#));
    assert!(answer.contains(r#""launch_claim": "<generated-id>""#));
}

#[test]
fn the_float_compare_allows_only_close_float_leaves() {
    let limits = (0.00001, 0.000001);
    let compare = |actual: Value, expected: Value| {
        let mut floats = Vec::new();
        same(&actual, &expected, "report", limits, &mut floats).map(|()| floats)
    };
    let leaf = |text: &str| serde_json::json!({"float": text});
    assert_eq!(
        compare(
            serde_json::json!({"a": [leaf("0.1000001"), "x"], "b": leaf("2500000.5")}),
            serde_json::json!({"a": [leaf("0.1"), "x"], "b": leaf("2500001.5")}),
        ),
        Ok(vec!["report.a[0]".to_string(), "report.b".to_string()])
    );
    assert!(compare(leaf("0.10002"), leaf("0.1")).is_err());
    assert!(compare(leaf("2500000.5"), leaf("2500010.5")).is_err());
    assert!(compare(leaf("nan"), leaf("nan")).is_err());
    assert!(compare(leaf("inf"), leaf("inf")).is_err());
    // A float wrapper with an extra field is not a float.
    assert!(compare(
        serde_json::json!({"float": "1.0", "extra": true}),
        leaf("1.0")
    )
    .is_err());
    assert!(compare(serde_json::json!("1.0"), leaf("1.0")).is_err());
    // Outside a float leaf the compare is typed and exact.
    assert!(compare(serde_json::json!({"n": 1}), serde_json::json!({"n": 1.0})).is_err());
    assert!(compare(serde_json::json!({"n": true}), serde_json::json!({"n": 1})).is_err());
    assert!(compare(
        serde_json::json!({"n": 1, "m": 2}),
        serde_json::json!({"n": 1})
    )
    .is_err());
    assert!(compare(serde_json::json!(["a"]), serde_json::json!(["a", "b"])).is_err());
    assert_eq!(
        compare(
            serde_json::json!({"int": "1"}),
            serde_json::json!({"int": "1"})
        ),
        Ok(Vec::new())
    );
    assert!(compare(
        serde_json::json!({"int": "1"}),
        serde_json::json!({"int": "2"})
    )
    .is_err());

    let report =
        serde_json::json!({"a": [leaf("1"), {"float": "1", "extra": 1}], "b": {"c": leaf("2")}});
    assert_eq!(count_floats(&report), 2);
}

#[test]
fn an_error_is_found_the_way_python_finds_it() {
    assert!(mentions_error(&serde_json::json!({"error": "x"})));
    assert!(mentions_error(&serde_json::json!(["ok", "error"])));
    assert!(mentions_error(&serde_json::json!("an error text")));
    assert!(!mentions_error(
        &serde_json::json!({"errors": [], "inner": {"error": 1}})
    ));
    assert!(!mentions_error(
        &serde_json::json!([{"error": 1}, "errors"])
    ));
    assert!(!mentions_error(&serde_json::json!(null)));
}

/// Issue #349: only the synthetic driver reads a plant; shipped crate code never does.
/// `test_home.rs` names each switch to remove it from an unmarked run (#1577).
#[test]
fn only_the_synthetic_drivers_read_the_plants() {
    let mut paths = Vec::new();
    files(&root().join("crates"), &mut paths);
    paths.retain(|path| path.extension().is_some_and(|kind| kind == "rs"));
    paths.retain(|path| !path.ends_with("crates/vault/src/test_home.rs"));
    for (plant, driver) in [
        (
            "CAREERBREW_RUST21_PLANT_UTC",
            "crates/teacher/src/synthetic.rs",
        ),
        ("CAREERBREW_RUST24_PLANT", "crates/reports/src/synthetic.rs"),
    ] {
        let mut readers: Vec<&str> = paths
            .iter()
            .filter(|path| fs::read_to_string(path).unwrap().contains(plant))
            .map(|path| path.strip_prefix(root()).unwrap().to_str().unwrap())
            .collect();
        readers.sort_unstable();
        assert_eq!(readers, [driver], "{plant}");
    }
}

#[test]
fn rust_05_settings_events_helpers_and_bulk_vault_match_python() {
    parity("rust05");
}

#[test]
fn rust_05_bulk_boundary_faults_stop_cleanly_and_retry() {
    parity("rust05-bulk-faults");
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
fn rust_14_live_health_review_and_notifications_match_python() {
    parity("rust14");
}

#[test]
fn rust_15_workday_records_and_stages_match_python() {
    parity("rust15");
}

#[test]
fn rust_16_work_day_execution_matches_python_and_shows_plants() {
    parity("rust16");
}

#[test]
fn rust_17_day_records_handoff_sent_pm_and_lessons_match_python() {
    parity("rust17");
}

#[test]
fn rust_18_evidence_promotion_and_ladder_match_python() {
    parity("rust18");
}

#[test]
fn rust_20_tutor_notion_and_providers_match_python() {
    parity("rust20");
}

#[test]
fn rust_21_goals_teacher_flow_and_the_utc_day_plant_match_python() {
    parity("rust21");
}

#[test]
fn rust_22_exercise_runner_matches_python_and_shows_the_wrong_class_plant() {
    parity("rust22");
}

#[test]
fn rust_23_routes_judge_and_voice_match_python() {
    parity("rust23");
}

#[test]
fn rust_24_reports_metrics_and_exports_match_python() {
    parity("rust24");
}
