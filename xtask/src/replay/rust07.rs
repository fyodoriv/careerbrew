//! Recorded replay of the rust-07 component phases.

use super::run::{digest, execute};
use super::{Violations, NO_PYTHON_HOME};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

pub(super) const CASE_IDS: &[&str] = &[
    "manifest-policy",
    "plugin-lifecycle",
    "command-ownership",
    "machine-readiness",
    "oauth-refs",
    "mcp-preflight",
    "managed-repair",
    "update-workflow",
    "cli-handlers",
];
const PRIVATE_MARKERS: &[&str] = &[
    "not-reported-old",
    "not-reported-new",
    "rotated-not-reported",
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

fn scan(folder: &Path, leaks: &mut BTreeSet<String>) -> Result<(), String> {
    if !folder.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(folder).map_err(|_| "cannot scan synthetic home")? {
        let path = entry.map_err(|_| "cannot scan synthetic entry")?.path();
        let metadata =
            std::fs::symlink_metadata(&path).map_err(|_| "cannot inspect synthetic entry")?;
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            scan(&path, leaks)?;
        } else if metadata.is_file() {
            let raw = std::fs::read(&path).map_err(|_| "cannot read synthetic entry")?;
            for marker in PRIVATE_MARKERS {
                if raw
                    .windows(marker.len())
                    .any(|window| window == marker.as_bytes())
                {
                    leaks.insert("credential".into());
                }
            }
        }
    }
    Ok(())
}

fn normalize_value(value: &mut Value, root: &Path, key: Option<&str>) {
    match value {
        Value::String(text) => {
            if key == Some("headersHelper") {
                *text = "<connection-helper>".into();
                return;
            }
            let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            *text = text
                .replace(&root.to_string_lossy().into_owned(), "<owned>")
                .replace(&canonical.to_string_lossy().into_owned(), "<owned>");
        }
        Value::Array(items) => {
            for item in items {
                normalize_value(item, root, key);
            }
        }
        Value::Object(items) => {
            for (key, item) in items {
                if matches!(key.as_str(), "installed_at" | "first_installed_at") {
                    *item = Value::String("<timestamp>".into());
                } else {
                    normalize_value(item, root, Some(key));
                }
            }
        }
        _ => {}
    }
}

fn normalized_path(path: &str) -> String {
    // Name the synthetic home explicitly in recorded trees. Escape literal
    // markers so a real file with the same spelling stays distinguishable.
    path.split('/')
        .map(|part| match part {
            "home" => "<fixture-home>".to_owned(),
            other => other.replace('<', "<<"),
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn fixture_home_paths_are_distinct_from_literal_markers() {
    let path = normalized_path(&["plugin", "home", "commands"].join("/"));
    assert_eq!(path, "plugin/<fixture-home>/commands");
    assert_ne!(path, normalized_path("plugin/<fixture-home>/commands"));
}

fn observed_files(root: &Path, folder: &Path) -> Result<Trace, String> {
    use std::os::unix::fs::MetadataExt;
    let mut found = BTreeMap::new();
    if !folder.exists() {
        return Ok(found);
    }
    for entry in std::fs::read_dir(folder).map_err(|_| "cannot list owned files")? {
        let path = entry.map_err(|_| "cannot list owned entry")?.path();
        if super::run::harness_mark(root, &path) || super::run::publication_lock(root, &path) {
            continue;
        }
        // The source fixture's VCS bookkeeping is not a plugin output. Git
        // commit/ref timing differs by engine invocation; installed files and
        // their hashes remain fully compared.
        if path.components().any(|part| part.as_os_str() == ".git") {
            continue;
        }
        let metadata =
            std::fs::symlink_metadata(&path).map_err(|_| "cannot inspect owned entry")?;
        let relative = normalized_path(
            &path
                .strip_prefix(root)
                .map_err(|_| "entry escaped root")?
                .to_string_lossy(),
        );
        let semantic = if metadata.is_dir() {
            format!("directory:{:o}", metadata.permissions().mode() & 0o777)
        } else if metadata.is_file() {
            let bytes = std::fs::read(&path).map_err(|_| "cannot read owned file")?;
            let mode = metadata.permissions().mode() & 0o777;
            let content = if bytes.starts_with(b"CBV1\n") {
                "sealed".to_owned()
            } else if relative.ends_with("keys/backup.key") || relative.ends_with("keys/pair.key") {
                "random".to_owned()
            } else if relative.ends_with(".yaml") || relative.ends_with(".yml") {
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| careerbrew_vault::json_yaml::yaml_read(text).ok())
                    .map(|value| {
                        let mut value = careerbrew_setup::value::from_canon(&value);
                        normalize_value(&mut value, root, None);
                        format!("yaml:{}", digest(value.to_string().as_bytes()))
                    })
                    .unwrap_or_else(|| digest(&bytes))
            } else if relative.ends_with(".json") {
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(text).ok())
                    .map(|mut value| {
                        normalize_value(&mut value, root, None);
                        format!("json:{}", digest(value.to_string().as_bytes()))
                    })
                    .unwrap_or_else(|| digest(&bytes))
            } else {
                digest(&bytes)
            };
            format!("file:{mode:o}:{content}")
        } else if metadata.file_type().is_symlink() {
            let target = std::fs::read_link(&path).map_err(|_| "cannot read owned link")?;
            let target = if target.is_absolute() {
                target
                    .strip_prefix(root)
                    .or_else(|_| {
                        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                        target.strip_prefix(canonical)
                    })
                    .map_err(|_| "absolute link target escaped its owned root")?
                    .as_os_str()
            } else {
                target.as_os_str()
            };
            format!("symlink:{}", digest(target.as_bytes()))
        } else {
            return Err("unsupported owned entry".into());
        };
        found.insert(
            relative,
            TraceEntry {
                semantic,
                inode: metadata.ino(),
                mtime: metadata.mtime(),
                mtime_nsec: metadata.mtime_nsec(),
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
        // repair_detail redirects output to an anonymous tempfile. On macOS
        // the unlink changes TMPDIR's mtime. Still count replacements, mode
        // changes and every surviving child on both platforms.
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

fn writes_sha256(writes: &Writes) -> String {
    digest(json!(writes).to_string().as_bytes())
}

fn component_side(root: &Path, program: &Path, plant: Option<&str>) -> Result<Vec<Phase>, String> {
    let scratch = tempfile::tempdir().map_err(|_| "cannot create rust-07 home")?;
    let owned = scratch.path().join("owned");
    let mut environment = super::oracle::environment(root, &owned, "rust-07")?;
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
        environment.insert("CAREERBREW_RUST07_PLANT_WRITE".into(), plant.into());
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
        let mut leaks = BTreeSet::new();
        scan(&owned, &mut leaks)?;
        if PRIVATE_MARKERS
            .iter()
            .any(|marker| stdout.contains(marker) || stderr.contains(marker))
        {
            leaks.insert("stream-credential".into());
        }
        phases.push(Phase {
            id: (*id).into(),
            ran: exit == Some(0),
            stdout_sha256: digest(stdout.as_bytes()),
            writes: semantic(&after),
            counts,
            error_class: String::new(),
            operations: Vec::new(),
            leaked: !leaks.is_empty(),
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
    let oracle = super::oracle::reference(root, "rust-07", CASE_IDS)?;
    if oracle.iter().any(|phase| !phase.ran || phase.leaked) {
        let failed = oracle
            .iter()
            .filter(|phase| !phase.ran || phase.leaked)
            .map(|phase| phase.id.as_str())
            .collect::<Vec<_>>();
        return Err(format!(
            "the rust-07 recorded reference failed or leaked at {failed:?}; verify refused"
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
        let passed = matched && extra + missing + changed + duplicates == 0 && !actual.leaked;
        violations.contract += u64::from(!matched);
        violations.side_effect += extra + changed;
        violations.missing_writes += missing;
        violations.duplicate_writes += duplicates;
        violations.privacy += u64::from(actual.leaked);
        if !matched && expected.id == "machine-readiness" {
            violations.role += 1;
        }
        if !matched
            && matches!(
                expected.id.as_str(),
                "manifest-policy" | "managed-repair" | "mcp-preflight"
            )
        {
            violations.authorization += 1;
        }
        cases.push(json!({
            "case": format!("component:{}", expected.id),
            "kind": "rust-07-component-phase",
            "passed": passed,
            "exit_matches": actual.ran,
            "semantic_match": actual.stdout_sha256 == expected.stdout_sha256,
            "comparison": "typed-results+semantic-write-map+phase-write-counts",
            "normalization": ["owned-path", "sealed-record", "generated-key", "connection-helper", "git-metadata-excluded"],
            "oracle_sha256": expected.stdout_sha256,
            "candidate_sha256": actual.stdout_sha256,
            "writes_match": extra + missing + changed == 0,
            "oracle_writes": expected.writes.len(),
            "candidate_writes": actual.writes.len(),
            "extra_writes": extra,
            "extra_write_paths": actual.writes.keys().filter(|path| !expected.writes.contains_key(*path)).collect::<Vec<_>>(),
            "missing_writes": missing,
            "changed_writes": changed,
            "changed_write_paths": changed_paths,
            "duplicate_writes": duplicates,
            "oracle_writes_sha256": writes_sha256(&expected.writes),
            "candidate_writes_sha256": writes_sha256(&actual.writes),
            "credential_leaked": actual.leaked,
        }));
    }
    Ok(())
}
