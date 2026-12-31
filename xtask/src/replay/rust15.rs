//! Recorded replay of the rust-15 component phases.

use super::run::{digest, execute};
use super::{Violations, NO_PYTHON_HOME};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const CASE_IDS: &[&str] = &[
    "status-schema",
    "question-records",
    "step-validation",
    "stage-readiness",
    "work-session",
    "legacy-receipts",
];
const PRIVATE_MARKERS: &[&str] = &["SYNTHCANARY", "private-name"];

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
    value
        .replace(&canonical.to_string_lossy().into_owned(), "<owned>")
        .replace(&root.to_string_lossy().into_owned(), "<owned>")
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
                if matches!(
                    key.as_str(),
                    "incarnation_id" | "record_id" | "project_incarnation" | "session_record"
                ) {
                    normalized.insert(key, Value::String("<identity>".into()));
                } else {
                    normalize_value(&mut item, root);
                    normalized.insert(normalized_text(&key, root), item);
                }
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
                } else if key == "ms" {
                    *item = Value::String("<elapsed>".into());
                } else {
                    normalize_event_times(item);
                }
            }
        }
        _ => {}
    }
}

fn observed_files(root: &Path, folder: &Path) -> Result<Trace, String> {
    use std::os::unix::fs::MetadataExt;
    let mut found = BTreeMap::new();
    if !folder.exists() {
        return Ok(found);
    }
    for entry in std::fs::read_dir(folder).map_err(|_| "cannot list rust-15 files")? {
        let path = entry.map_err(|_| "cannot list rust-15 entry")?.path();
        if super::run::harness_mark(root, &path)
            || super::run::publication_lock(root, &path)
            || super::run::recheck_marks(root, &path)
        {
            continue;
        }
        let metadata =
            std::fs::symlink_metadata(&path).map_err(|_| "cannot inspect rust-15 file")?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| "rust-15 entry escaped its root")?
            .to_string_lossy()
            .into_owned();
        if relative == "write-operations.log" || relative.ends_with("writes.log") {
            continue;
        }
        let semantic = if metadata.is_dir() {
            format!("directory:{:o}", metadata.permissions().mode() & 0o777)
        } else if metadata.is_file() {
            let bytes = std::fs::read(&path).map_err(|_| "cannot read rust-15 file")?;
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
            let target = std::fs::read_link(&path).map_err(|_| "cannot read rust-15 link")?;
            format!("symlink:{}", digest(target.as_os_str().as_bytes()))
        } else {
            return Err("unsupported rust-15 entry".into());
        };
        // The recheck marks appear in `state` and stay out of the compare, so the
        // time of this one folder says nothing. All else in it is its own entry.
        let timed = relative != "state" || !metadata.is_dir();
        found.insert(
            relative,
            TraceEntry {
                semantic,
                inode: metadata.ino(),
                mtime: if timed { metadata.mtime() } else { 0 },
                mtime_nsec: if timed { metadata.mtime_nsec() } else { 0 },
            },
        );
        if metadata.is_dir() {
            found.extend(observed_files(root, &path)?);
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
    let scratch = tempfile::tempdir().map_err(|_| "cannot create rust-15 home")?;
    let owned = scratch.path().join("owned");
    let mut environment = super::oracle::environment(root, &owned, "rust-15")?;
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
        environment.insert("CAREERBREW_RUST15_PLANT_WRITE".into(), plant.into());
    }
    let mut phases = Vec::new();
    let mut state = observed_files(&owned, &owned)?;
    let mut logs = super::oracle::WriteLogs::default();
    for id in CASE_IDS {
        let mut command = Command::new(program);
        command.args(["--case", id]);
        command.current_dir(root).env_clear().envs(&environment);
        let (_, exit, stdout, stderr) = execute(command)?;
        let after = observed_files(&owned, &owned)?;
        let counts = write_counts(&state, &after);
        let stdout = normalized_text(&stdout, &owned);
        let stdout = if *id == "work-session" {
            super::question_hours::recorded(&stdout)
        } else {
            stdout
        };
        let operations = logs.appended(&owned, normalized_text)?;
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
    let oracle = super::oracle::reference(root, "rust-15", CASE_IDS)?;
    if oracle.iter().any(|phase| !phase.ran || phase.leaked) {
        let failed = oracle
            .iter()
            .filter(|phase| !phase.ran || phase.leaked)
            .map(|phase| phase.id.as_str())
            .collect::<Vec<_>>();
        return Err(format!(
            "the rust-15 recorded reference failed or leaked at {failed:?}; verify refused"
        ));
    }
    let answer = component_side(root, candidate, plant)?;
    if answer.len() != oracle.len() {
        return Err("the rust-15 candidate did not run every registered case".into());
    }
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
            "case": format!("component:{}", expected.id), "kind": "rust-15-component-phase", "passed": passed,
            "exit_matches": actual.ran, "semantic_match": actual.stdout_sha256 == expected.stdout_sha256,
            "comparison": "typed-results+semantic-write-map+phase-write-counts+write-operations", "normalization": ["owned-path", "sealed-record", "session-and-project-identity", "generated-key", "event-timestamp"],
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

#[cfg(test)]
mod tests {
    use super::{observed_files, write_counts};
    use std::fs;

    #[test]
    fn recheck_marks_are_no_write_and_other_state_files_are() {
        let dir = tempfile::tempdir().unwrap();
        let owned = dir.path();
        fs::create_dir(owned.join("state")).unwrap();
        let old = fs::File::open(owned.join("state")).unwrap();
        old.set_modified(std::time::UNIX_EPOCH).unwrap();
        let before = observed_files(owned, owned).unwrap();
        let marks = owned.join("state/careerbrew/rechecks");
        fs::create_dir_all(&marks).unwrap();
        fs::write(marks.join("0a".repeat(32)), "").unwrap();
        let after = observed_files(owned, owned).unwrap();
        assert!(write_counts(&before, &after).is_empty());
        fs::write(owned.join("state/extra"), "x").unwrap();
        let other = observed_files(owned, owned).unwrap();
        assert_eq!(
            write_counts(&after, &other).into_iter().collect::<Vec<_>>(),
            [("state/extra".to_owned(), 1)]
        );
    }
}
