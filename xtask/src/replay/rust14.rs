//! Recorded replay of the rust-14 component phases.

#[path = "calendar_goal.rs"]
mod calendar_goal;

use super::run::{digest, execute};
use super::{Violations, NO_PYTHON_HOME};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const CASE_IDS: &[&str] = &[
    "source-roster",
    "live-cycle",
    "acquisition-health",
    "direct-health",
    "listen-drafts",
    "link-review",
    "review-selection",
    "notify-dedup",
    "notify-time",
    "notify-project-quiet",
    "notify-suggestions",
    "cli-adapters",
];
const PRIVATE_MARKERS: &[&str] = &[
    "LIVEZEBRA",
    "LISTENZEBRA",
    "PROJECTZEBRA",
    "CANARYNOTIFY",
    "synthetic-not-reported",
];
/// The workloads that save drafts, and so write their receipts (#58).
const RECEIPT_FOLDERS: &[&str] = &[
    "data/rust14-workload/cli-adapters/data/drafts/waiting",
    "data/rust14-workload/existing-draft/data/drafts/waiting",
    "data/rust14-workload/link-review/data/drafts/waiting",
    "data/rust14-workload/listen-drafts/data/drafts/waiting",
    "data/rust14-workload/live-cycle/data/drafts/waiting",
];

#[derive(Clone, PartialEq)]
struct TraceEntry {
    semantic: String,
    inode: u64,
    mtime: i64,
    mtime_nsec: i64,
}

type Trace = BTreeMap<String, TraceEntry>;
type Writes = BTreeMap<String, String>;

use super::oracle::Phase;

fn normalized_text(value: &str, root: &Path) -> String {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let value = value
        .replace(&canonical.to_string_lossy().into_owned(), "<owned>")
        .replace(&root.to_string_lossy().into_owned(), "<owned>");
    let mut out = String::with_capacity(value.len());
    let mut token = String::new();
    for ch in value.chars() {
        if ch.is_ascii_hexdigit() {
            token.push(ch);
        } else {
            if token.len() == 32 {
                out.push_str("<generated-id>");
            } else {
                out.push_str(&token);
            }
            token.clear();
            out.push(ch);
        }
    }
    if token.len() == 32 {
        out.push_str("<generated-id>");
    } else {
        out.push_str(&token);
    }
    out
}

fn normalize_value(value: &mut Value, root: &Path) {
    match value {
        Value::String(text) => *text = normalized_text(text, root),
        Value::Array(items) => {
            for item in items {
                normalize_value(item, root);
            }
        }
        Value::Object(items) => {
            let old = std::mem::take(items);
            let mut normalized = Map::new();
            for (key, mut item) in old {
                if key == "incarnation_id" {
                    item = Value::String("<generated-id>".into());
                } else if key == "launch_claim" {
                    item = Value::String("<generated-claim>".into());
                } else {
                    normalize_value(&mut item, root);
                }
                normalized.insert(normalized_text(&key, root), item);
            }
            *items = normalized;
        }
        _ => {}
    }
}

fn normalize_event_times(value: &mut Value) {
    match value {
        Value::Array(items) => {
            for item in items {
                normalize_event_times(item);
            }
        }
        Value::Object(items) => {
            for (key, item) in items {
                if key == "ts" {
                    *item = Value::String("<event-time>".into());
                } else {
                    normalize_event_times(item);
                }
            }
        }
        _ => {}
    }
}

fn observed_files(root: &Path, folder: &Path, notifier: &Path) -> Result<Trace, String> {
    use std::os::unix::fs::MetadataExt;
    let mut found = BTreeMap::new();
    if !folder.exists() {
        return Ok(found);
    }
    for entry in std::fs::read_dir(folder).map_err(|_| "cannot list rust-14 files")? {
        let path = entry.map_err(|_| "cannot list rust-14 entry")?.path();
        if super::run::harness_mark(root, &path) || super::run::publication_lock(root, &path) {
            continue;
        }
        let metadata =
            std::fs::symlink_metadata(&path).map_err(|_| "cannot inspect rust-14 file")?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| "rust-14 entry escaped its root")?
            .to_string_lossy()
            .into_owned();
        if relative == "write-operations.log" {
            continue;
        }
        let semantic = if metadata.is_dir() {
            format!("directory:{:o}", metadata.permissions().mode() & 0o777)
        } else if metadata.is_file() {
            let bytes = std::fs::read(&path).map_err(|_| "cannot read rust-14 file")?;
            let mode = metadata.permissions().mode() & 0o777;
            let content = if relative.ends_with("keys/backup.key") {
                "generated-key".to_owned()
            } else if bytes.starts_with(b"CBV1\n") {
                "sealed".to_owned()
            } else if relative.ends_with(".yaml") || relative.ends_with(".yml") {
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| careerbrew_vault::json_yaml::yaml_read(text).ok())
                    .map(|value| {
                        let mut value = careerbrew_setup::value::from_canon(&value);
                        normalize_value(&mut value, root);
                        format!("yaml:{}", digest(value.to_string().as_bytes()))
                    })
                    .unwrap_or_else(|| digest(&bytes))
            } else if relative.ends_with(".json") {
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(text).ok())
                    .map(|mut value| {
                        normalize_value(&mut value, root);
                        format!("json:{}", digest(value.to_string().as_bytes()))
                    })
                    .unwrap_or_else(|| digest(&bytes))
            } else if relative.ends_with(".jsonl") {
                std::str::from_utf8(&bytes)
                    .ok()
                    .map(|text| {
                        let rows = text
                            .lines()
                            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                            .map(|mut value| {
                                normalize_value(&mut value, root);
                                if relative.ends_with("logs/events.jsonl") {
                                    normalize_event_times(&mut value);
                                }
                                value
                            })
                            .collect::<Vec<_>>();
                        format!(
                            "jsonl:{}",
                            digest(Value::Array(rows).to_string().as_bytes())
                        )
                    })
                    .unwrap_or_else(|| digest(&bytes))
            } else {
                digest(&bytes)
            };
            format!("file:{mode:o}:{content}")
        } else if metadata.file_type().is_symlink() {
            let target = std::fs::read_link(&path).map_err(|_| "cannot read rust-14 link")?;
            if target == notifier {
                "symlink:<repo>/tests/fixtures/notifier/fake-notifier.sh".to_owned()
            } else {
                format!("symlink:{}", digest(target.as_os_str().as_bytes()))
            }
        } else {
            return Err("unsupported rust-14 entry".into());
        };
        // Native only (#58): a receipt of a saved draft. The folder is still
        // walked, so anything else in it is reported.
        if !super::receipts::native_receipt(RECEIPT_FOLDERS, root, &relative, &metadata) {
            found.insert(
                relative,
                TraceEntry {
                    semantic,
                    inode: metadata.ino(),
                    mtime: metadata.mtime(),
                    mtime_nsec: metadata.mtime_nsec(),
                },
            );
        }
        if metadata.is_dir() {
            found.extend(observed_files(root, &path, notifier)?);
        }
    }
    Ok(found)
}

fn semantic(trace: &Trace) -> Writes {
    trace
        .iter()
        .map(|(path, entry)| (path.clone(), entry.semantic.clone()))
        .collect()
}

fn write_counts(before: &Trace, after: &Trace) -> BTreeMap<String, u64> {
    let mut counts = BTreeMap::new();
    for (path, entry) in after {
        // `plugin add` reads its candidate in a folder of its own under TMPDIR,
        // which changes the time of TMPDIR. Still count replacements, mode
        // changes and every surviving child.
        if path == "tmp"
            && before
                .get(path)
                .is_some_and(|old| old.inode == entry.inode && old.semantic == entry.semantic)
        {
            continue;
        }
        if before.get(path) != Some(entry) {
            *counts.entry(path.clone()).or_insert(0) += 1;
        }
    }
    for path in before.keys().filter(|path| !after.contains_key(*path)) {
        *counts.entry(path.clone()).or_insert(0) += 1;
    }
    counts
}

fn diff(oracle: &Writes, candidate: &Writes) -> (u64, u64, u64) {
    let extra = candidate
        .keys()
        .filter(|path| !oracle.contains_key(*path))
        .count() as u64;
    let missing = oracle
        .keys()
        .filter(|path| !candidate.contains_key(*path))
        .count() as u64;
    let changed = oracle
        .iter()
        .filter(|(path, value)| candidate.get(*path).is_some_and(|other| other != *value))
        .count() as u64;
    (extra, missing, changed)
}

fn candidate_paths(left: &Writes, right: &Writes) -> Vec<String> {
    left.keys()
        .filter(|path| !right.contains_key(*path))
        .cloned()
        .collect()
}

fn writes_sha256(writes: &Writes) -> String {
    digest(json!(writes).to_string().as_bytes())
}

fn component_side(root: &Path, program: &Path, plant: Option<&str>) -> Result<Vec<Phase>, String> {
    let scratch = tempfile::tempdir().map_err(|_| "cannot create rust-14 home")?;
    let owned = scratch.path().join("owned");
    let mut environment = super::oracle::environment(root, &owned, "rust-14")?;
    let write_trace = owned.join("write-operations.log");
    environment.remove("PYTHONPATH");
    environment.insert(
        "PYTHONHOME".into(),
        scratch
            .path()
            .join(NO_PYTHON_HOME)
            .to_string_lossy()
            .into_owned(),
    );
    if let Some(plant) = plant {
        environment.insert("CAREERBREW_RUST14_PLANT_WRITE".into(), plant.into());
    }
    // Both engines link to the same tracked fixture, even when Python
    // runs in a separate checkout. Its contents are part of the signature.
    let notifier = root
        .join("tests/fixtures/notifier/fake-notifier.sh")
        .canonicalize()
        .map_err(|_| "missing fake notifier")?;
    let mut phases = Vec::new();
    let mut state = observed_files(&owned, &owned, &notifier)?;
    for id in CASE_IDS {
        let operations_before = std::fs::read_to_string(&write_trace)
            .unwrap_or_default()
            .len();
        let mut command = Command::new(program);
        command.args(["--case", id]);
        command.current_dir(root).env_clear().envs(&environment);
        let (_, exit, stdout, stderr) = execute(command)?;
        let after = observed_files(&owned, &owned, &notifier)?;
        let counts = write_counts(&state, &after);
        let stdout = normalized_text(&stdout, &owned);
        let stdout = if *id == "notify-suggestions" && exit == Some(0) {
            calendar_goal::recorded(&stdout)?
        } else {
            stdout
        };
        let operation_text = std::fs::read_to_string(&write_trace).unwrap_or_default();
        let operation_start = if operation_text.len() < operations_before {
            0
        } else {
            operations_before
        };
        let operations = operation_text[operation_start..]
            .lines()
            .map(|line| normalized_text(line, &owned))
            .collect::<Vec<_>>();
        let operations = super::receipts::without_receipt_writes(RECEIPT_FOLDERS, operations);
        let leaked = PRIVATE_MARKERS
            .iter()
            .any(|marker| stdout.contains(marker) || stderr.contains(marker));
        phases.push(Phase {
            id: (*id).into(),
            ran: exit == Some(0),
            stdout_sha256: digest(stdout.as_bytes()),
            writes: semantic(&after),
            counts,
            error_class: String::new(),
            operations,
            leaked,
        });
        state = after;
    }
    Ok(phases)
}

pub(super) fn component_cases(
    root: &Path,
    candidate: &Path,
    plant: Option<&str>,
    cases: &mut Vec<Value>,
    violations: &mut Violations,
) -> Result<(), String> {
    let mut oracle = super::oracle::reference(root, "rust-14", CASE_IDS)?;
    // Intentional difference #3364. Keep the initial plan write. Python
    // wrote it a second time after saving the goal despite the failed read.
    let phase = oracle
        .iter_mut()
        .find(|p| p.id == "notify-suggestions")
        .ok_or("missing notification phase")?;
    let plan = "<owned>/data/rust14-workload/goal-existing/data/day/plan-2026-10-25.json";
    let writes: Vec<_> = phase
        .operations
        .iter()
        .enumerate()
        .filter_map(|(index, path)| (path == plan).then_some(index))
        .collect();
    let [_, overwrite] = writes.as_slice() else {
        return Err("expected two recorded goal plan writes".into());
    };
    phase.operations.remove(*overwrite);
    if oracle.iter().any(|phase| !phase.ran || phase.leaked) {
        let failed = oracle
            .iter()
            .filter(|phase| !phase.ran || phase.leaked)
            .map(|phase| phase.id.as_str())
            .collect::<Vec<_>>();
        return Err(format!(
            "the rust-14 recorded reference failed or leaked at {failed:?}; verify refused"
        ));
    }
    let answer = component_side(root, candidate, plant)?;
    for (expected, actual) in oracle.iter().zip(&answer) {
        let matched = actual.ran && actual.stdout_sha256 == expected.stdout_sha256;
        let (extra, missing, changed) = diff(&expected.writes, &actual.writes);
        let duplicates = actual
            .counts
            .iter()
            .map(|(path, count)| {
                count.saturating_sub(expected.counts.get(path).copied().unwrap_or(0))
            })
            .sum::<u64>();
        let operation_extra = actual
            .operations
            .len()
            .saturating_sub(expected.operations.len()) as u64;
        let operation_missing = expected
            .operations
            .len()
            .saturating_sub(actual.operations.len()) as u64;
        let operation_changed = u64::from(
            operation_extra == 0
                && operation_missing == 0
                && actual.operations != expected.operations,
        );
        let changed_paths = expected
            .writes
            .iter()
            .filter(|(path, value)| {
                actual
                    .writes
                    .get(*path)
                    .is_some_and(|other| other != *value)
            })
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        let extra_paths = candidate_paths(&actual.writes, &expected.writes);
        let missing_paths = candidate_paths(&expected.writes, &actual.writes);
        let passed = matched
            && extra
                + missing
                + changed
                + duplicates
                + operation_extra
                + operation_missing
                + operation_changed
                == 0
            && !actual.leaked;
        violations.contract += u64::from(!matched);
        violations.side_effect += extra + changed + operation_changed;
        violations.missing_writes += missing + operation_missing;
        violations.duplicate_writes += duplicates + operation_extra;
        violations.privacy += u64::from(actual.leaked);
        cases.push(json!({
            "case": format!("component:{}", expected.id), "kind": "rust-14-component-phase", "passed": passed,
            "exit_matches": actual.ran, "semantic_match": actual.stdout_sha256 == expected.stdout_sha256,
            "comparison": "typed-results+semantic-write-map+phase-write-counts+write-operations", "normalization": ["owned-path", "sealed-record", "generated-key", "event-timestamp"],
            "oracle_sha256": expected.stdout_sha256, "candidate_sha256": actual.stdout_sha256,
            "writes_match": extra + missing + changed == 0, "oracle_writes": expected.writes.len(), "candidate_writes": actual.writes.len(),
            "write_operations_match": actual.operations == expected.operations, "oracle_write_operations": expected.operations.len(), "candidate_write_operations": actual.operations.len(),
            "extra_writes": extra, "missing_writes": missing, "changed_writes": changed,
            "extra_write_paths": extra_paths, "missing_write_paths": missing_paths, "changed_write_paths": changed_paths, "duplicate_writes": duplicates,
            "oracle_writes_sha256": writes_sha256(&expected.writes), "candidate_writes_sha256": writes_sha256(&actual.writes), "credential_leaked": actual.leaked,
        }));
    }
    Ok(())
}
