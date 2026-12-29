//! Recorded replay of the rust-10 component phases.

use super::run::{digest, execute};
use super::{Violations, NO_PYTHON_HOME};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const CASE_IDS: &[&str] = &[
    "session-lifecycle",
    "claims-and-drafts",
    "agent-activity",
    "reply-fit",
    "prior-selection",
    "cli-handlers",
];
const PRIVATE_MARKERS: &[&str] = &["SYNTHCANARY"];
/// The workloads that save drafts, and so write their receipts (#58).
const RECEIPT_FOLDERS: &[&str] = &[
    "data/rust10-workload/claims-and-drafts/data/drafts/waiting",
    "data/rust10-workload/cli-handlers/data/drafts/waiting",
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

fn normalize_value(value: &mut Value, root: &Path) {
    match value {
        Value::String(text) => {
            let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            *text = text
                .replace(&root.to_string_lossy().into_owned(), "<owned>")
                .replace(&canonical.to_string_lossy().into_owned(), "<owned>");
        }
        Value::Array(items) => {
            for item in items {
                normalize_value(item, root);
            }
        }
        Value::Object(items) => {
            for (key, item) in items {
                if matches!(
                    key.as_str(),
                    "incarnation_id" | "record_id" | "project_incarnation" | "session_record"
                ) {
                    *item = Value::String("<identity>".into());
                } else {
                    normalize_value(item, root);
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
    for entry in std::fs::read_dir(folder).map_err(|_| "cannot list rust-10 files")? {
        let path = entry.map_err(|_| "cannot list rust-10 entry")?.path();
        if super::run::harness_mark(root, &path) || super::run::publication_lock(root, &path) {
            continue;
        }
        let metadata =
            std::fs::symlink_metadata(&path).map_err(|_| "cannot inspect rust-10 file")?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| "rust-10 entry escaped its root")?
            .to_string_lossy()
            .into_owned();
        let semantic = if metadata.is_dir() {
            format!("directory:{:o}", metadata.permissions().mode() & 0o777)
        } else if metadata.is_file() {
            let bytes = std::fs::read(&path).map_err(|_| "cannot read rust-10 file")?;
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
            let target = std::fs::read_link(&path).map_err(|_| "cannot read rust-10 link")?;
            format!("symlink:{}", digest(target.as_os_str().as_bytes()))
        } else {
            return Err("unsupported rust-10 entry".into());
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
    let scratch = tempfile::tempdir().map_err(|_| "cannot create rust-10 home")?;
    let owned = scratch.path().join("owned");
    let mut environment = super::oracle::environment(root, &owned, "rust-10")?;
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
        environment.insert("CAREERBREW_RUST10_PLANT_WRITE".into(), plant.into());
    }
    let mut phases = Vec::new();
    let mut state = observed_files(&owned, &owned)?;
    for id in CASE_IDS {
        let mut command = Command::new(program);
        command.args(["--case", id]);
        command.current_dir(root).env_clear().envs(&environment);
        let (_, exit, stdout, stderr) = execute(command)?;
        let after = observed_files(&owned, &owned)?;
        let counts = write_counts(&state, &after);
        let leaked = PRIVATE_MARKERS
            .iter()
            .any(|marker| stdout.contains(marker) || stderr.contains(marker));
        phases.push(Phase {
            id: (*id).into(),
            ran: exit == Some(0),
            stdout_sha256: digest(stdout.as_bytes()),
            writes: semantic(&after),
            counts,
            operations: Vec::new(),
            leaked,
            error_class: stderr
                .trim()
                .strip_prefix("sessions-component: ")
                .unwrap_or(stderr.trim())
                .to_owned(),
        });
        state = after;
    }
    if plant == Some("duplicate") {
        let mut command = Command::new(program);
        command.args(["--case", "duplicate-write-control"]);
        command
            .current_dir(root)
            .env_clear()
            .envs(&environment)
            .env("CAREERBREW_ENCRYPT", "off");
        let (_, exit, stdout, stderr) = execute(command)?;
        let after = observed_files(&owned, &owned)?;
        let counts = write_counts(&state, &after);
        let leaked = PRIVATE_MARKERS
            .iter()
            .any(|marker| stdout.contains(marker) || stderr.contains(marker));
        phases.push(Phase {
            id: "duplicate-write-control".into(),
            ran: exit == Some(0),
            stdout_sha256: digest(stdout.as_bytes()),
            writes: semantic(&after),
            counts,
            operations: Vec::new(),
            leaked,
            error_class: stderr
                .trim()
                .strip_prefix("sessions-component: ")
                .unwrap_or(stderr.trim())
                .to_owned(),
        });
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
    let oracle = super::oracle::reference(root, "rust-10", CASE_IDS)?;
    if oracle.iter().any(|phase| !phase.ran || phase.leaked) {
        let failed = oracle
            .iter()
            .filter(|phase| !phase.ran || phase.leaked)
            .map(|phase| phase.id.as_str())
            .collect::<Vec<_>>();
        return Err(format!(
            "the rust-10 recorded reference failed or leaked at {failed:?}; verify refused"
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
        let passed = matched && extra + missing + changed + duplicates == 0 && !actual.leaked;
        violations.contract += u64::from(!matched);
        violations.side_effect += extra + changed;
        violations.missing_writes += missing;
        violations.duplicate_writes += duplicates;
        violations.privacy += u64::from(actual.leaked);
        cases.push(json!({
            "case": format!("component:{}", expected.id), "kind": "rust-10-component-phase", "passed": passed,
            "exit_matches": actual.ran, "semantic_match": actual.stdout_sha256 == expected.stdout_sha256,
            "comparison": "typed-results+semantic-write-map+phase-write-counts", "normalization": ["owned-path", "sealed-record", "session-and-project-identity", "generated-key"],
            "oracle_sha256": expected.stdout_sha256, "candidate_sha256": actual.stdout_sha256,
            "writes_match": extra + missing + changed == 0, "oracle_writes": expected.writes.len(), "candidate_writes": actual.writes.len(),
            "extra_writes": extra, "missing_writes": missing, "changed_writes": changed,
            "extra_write_paths": extra_paths, "missing_write_paths": missing_paths,
            "changed_write_paths": changed_paths, "duplicate_writes": duplicates,
            "oracle_writes_sha256": writes_sha256(&expected.writes), "candidate_writes_sha256": writes_sha256(&actual.writes), "credential_leaked": actual.leaked,
        }));
    }
    if plant == Some("duplicate") {
        let actual = answer
            .last()
            .filter(|phase| phase.id == "duplicate-write-control")
            .ok_or("the duplicate-write control did not run")?;
        let expected = oracle.last().ok_or("the oracle has no final state")?;
        let (extra, missing, changed) = diff(&expected.writes, &actual.writes);
        let duplicates = actual.counts.values().sum::<u64>();
        let passed =
            actual.ran && extra + missing + changed == 0 && duplicates == 0 && !actual.leaked;
        violations.contract += u64::from(!actual.ran);
        violations.side_effect += extra + changed;
        violations.missing_writes += missing;
        violations.duplicate_writes += duplicates;
        violations.privacy += u64::from(actual.leaked);
        cases.push(json!({
            "case": "component:duplicate-write-control", "kind": "rust-10-component-phase", "passed": passed,
            "exit_matches": actual.ran, "error_class": actual.error_class, "semantic_match": true,
            "comparison": "expected-path+observed-phase-transition", "normalization": ["owned-path", "sealed-record", "session-and-project-identity", "generated-key"],
            "oracle_sha256": expected.stdout_sha256, "candidate_sha256": actual.stdout_sha256,
            "writes_match": extra + missing + changed == 0, "oracle_writes": expected.writes.len(), "candidate_writes": actual.writes.len(),
            "extra_writes": extra, "missing_writes": missing, "changed_writes": changed,
            "extra_write_paths": candidate_paths(&actual.writes, &expected.writes),
            "missing_write_paths": candidate_paths(&expected.writes, &actual.writes),
            "changed_write_paths": [], "duplicate_writes": duplicates,
            "oracle_writes_sha256": writes_sha256(&expected.writes), "candidate_writes_sha256": writes_sha256(&actual.writes), "credential_leaked": actual.leaked,
        }));
    }
    Ok(())
}
