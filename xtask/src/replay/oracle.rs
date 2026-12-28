//! The per-case oracle for stateful component verification. Each step owns one
//! fresh home. The candidate must reproduce every intermediate state.
use super::run::owned_environment;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub(super) const PIN: &str = "f4a32505a46f3b1a1fc359944996f9b5dc238c23";
const FILE: &str = "xtask/tests/fixtures/oracle/verify.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Phase {
    pub id: String,
    pub ran: bool,
    pub stdout_sha256: String,
    pub writes: BTreeMap<String, String>,
    pub counts: BTreeMap<String, u64>,
    pub operations: Vec<String>,
    pub leaked: bool,
    // Only the duplicate-write control uses this diagnostic.
    #[serde(skip)]
    pub error_class: String,
}

// A phase may create several independent workspaces. A new log can
// appear anywhere in read_dir order. Keep a cursor for each file and
// visit the logs by path, preserving the original order within each.
#[derive(Default)]
pub(super) struct WriteLogs(BTreeMap<PathBuf, Vec<String>>);

impl WriteLogs {
    fn collect(
        &mut self,
        root: &Path,
        folder: &Path,
        normalize: fn(&str, &Path) -> String,
    ) -> Result<(), String> {
        for entry in fs::read_dir(folder).map_err(|_| "cannot list write logs")? {
            let entry = entry.map_err(|_| "cannot list write log")?;
            let kind = entry.file_type().map_err(|_| "cannot inspect write log")?;
            if kind.is_dir() {
                self.collect(root, &entry.path(), normalize)?;
            } else if kind.is_file() && entry.file_name() == "writes.log" {
                let text = fs::read_to_string(entry.path()).map_err(|_| "cannot read write log")?;
                self.0.insert(
                    entry.path(),
                    text.lines().map(|line| normalize(line, root)).collect(),
                );
            }
        }
        Ok(())
    }

    pub(super) fn appended(
        &mut self,
        root: &Path,
        normalize: fn(&str, &Path) -> String,
    ) -> Result<Vec<String>, String> {
        let mut current = Self::default();
        current.collect(root, root, normalize)?;
        let mut added = Vec::new();
        for (path, lines) in &current.0 {
            let prefix = self.0.get(path).map(Vec::as_slice).unwrap_or_default();
            let tail = lines
                .strip_prefix(prefix)
                .ok_or("write log truncated or rewritten")?;
            added.extend_from_slice(tail);
        }
        if self.0.keys().any(|path| !current.0.contains_key(path)) {
            return Err("write log disappeared".into());
        }
        *self = current;
        Ok(added)
    }
}

#[derive(Deserialize)]
struct Suite {
    revision: String,
    steps: BTreeMap<String, Step>,
}

#[derive(Deserialize)]
struct Step {
    cases: Vec<Phase>,
}

// The comparator needs the complete tree after each phase. Store only
// changes from the preceding phase so each file appears once per write.
const REMOVED: &str = "<removed>";

fn expand(cases: &mut [Phase]) -> Result<(), String> {
    let mut tree = BTreeMap::new();
    for phase in cases {
        for (path, entry) in std::mem::take(&mut phase.writes) {
            if entry == REMOVED {
                tree.remove(&path)
                    .ok_or("unknown deleted verification path")?;
            } else {
                tree.insert(path, entry);
            }
        }
        phase.writes = tree.clone();
    }
    Ok(())
}

pub(super) fn environment(
    root: &Path,
    home: &Path,
    id: &str,
) -> Result<BTreeMap<String, String>, String> {
    let mut env = owned_environment(root, home)?;
    // The recording used UTC. Exercise the candidate in the caller's zone
    // even though each component clears its environment.
    let zone = std::env::var("TZ").ok();
    env.insert(
        "TZ".into(),
        zone.filter(|s| !s.is_empty())
            .unwrap_or_else(|| "UTC".into()),
    );
    if matches!(
        id,
        "rust-14" | "rust-15" | "rust-16" | "rust-17" | "rust-18"
    ) {
        let trace = home
            .join("write-operations.log")
            .to_string_lossy()
            .into_owned();
        if id == "rust-14" {
            env.insert("CAREERBREW_RUST14_WRITE_TRACE".into(), trace.clone());
        }
        env.insert("CAREERBREW_RUST13_WRITE_TRACE".into(), trace);
    }
    Ok(env)
}

fn validate(step: &Step, ids: &[&str]) -> Result<(), String> {
    if ids.is_empty()
        || !step
            .cases
            .iter()
            .map(|phase| phase.id.as_str())
            .eq(ids.iter().copied())
    {
        return Err("the recording holds another case order".into());
    }
    if step.cases.iter().any(|phase| !phase.ran || phase.leaked) {
        return Err("failed or leaking recording, replay refused".into());
    }
    Ok(())
}

/// Intentional difference (#3131): the recording saves the history before the
/// day that it repeats. The native program saves the day first, so a stop
/// between the two writes loses no result. Any other order still differs.
fn day_before_history(operations: &mut [String]) {
    let mut at = 0;
    while at + 1 < operations.len() {
        let day = operations[at]
            .strip_suffix("work-history.json")
            .and_then(|folder| operations[at + 1].strip_prefix(folder))
            .and_then(|name| name.strip_prefix("work-")?.strip_suffix(".json"))
            .is_some_and(|day| day.parse::<chrono::NaiveDate>().is_ok());
        if day {
            operations.swap(at, at + 1);
            at += 1;
        }
        at += 1;
    }
}

/// The recorded phases of one step, each with its complete tree.
pub(super) fn reference(root: &Path, id: &str, ids: &[&str]) -> Result<Vec<Phase>, String> {
    let mut suite: Suite = serde_json::from_slice(
        &fs::read(root.join(FILE)).map_err(|_| "missing verification records")?,
    )
    .map_err(|_| "invalid verification records")?;
    if suite.revision != PIN {
        return Err("stale recording revision".into());
    }
    let mut step = suite
        .steps
        .remove(id)
        .ok_or_else(|| format!("no recording for {id}"))?;
    validate(&step, ids)?;
    expand(&mut step.cases)?;
    for phase in &mut step.cases {
        day_before_history(&mut phase.operations);
    }
    Ok(step.cases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::rust07::CASE_IDS;

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }

    #[test]
    fn verification_rejects_stale_and_unused_cases() {
        let mut suite: Suite =
            serde_json::from_slice(&fs::read(root().join(FILE)).unwrap()).unwrap();
        let step = suite.steps.get_mut("rust-07").unwrap();
        validate(step, CASE_IDS).unwrap();
        assert!(validate(step, &[]).is_err());
        assert!(validate(step, &CASE_IDS[1..]).is_err());
        step.cases.swap(0, 1);
        assert!(validate(step, CASE_IDS).is_err());
        step.cases.swap(0, 1);
        step.cases[0].leaked = true;
        assert!(validate(step, CASE_IDS).is_err());
        step.cases[0].leaked = false;
        step.cases[0].ran = false;
        assert!(validate(step, CASE_IDS).is_err());

        let stale = tempfile::tempdir().unwrap();
        let file = stale.path().join(FILE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text = fs::read_to_string(root().join(FILE)).unwrap();
        fs::write(&file, text.replace(PIN, &"0".repeat(40))).unwrap();
        let refused = reference(stale.path(), "rust-07", CASE_IDS).err();
        assert_eq!(refused.as_deref(), Some("stale recording revision"));
    }

    #[test]
    fn only_a_day_after_its_history_changes_place() {
        let owned = |name: &str| format!("<owned>/day/{name}");
        let (day, history) = (owned("work-2026-11-02.json"), owned("work-history.json"));
        let mut operations = [&day, &history, &day, &history].map(String::clone);
        day_before_history(&mut operations);
        assert_eq!(operations.each_ref(), [&day, &day, &history, &history]);
        for other in [
            owned("handoff-2026-11-02.json"),
            "<owned>/other/work-2026-11-02.json".to_owned(),
        ] {
            let mut operations = [&history, &other].map(String::clone);
            day_before_history(&mut operations);
            assert_eq!(operations.each_ref(), [&history, &other]);
        }
    }

    #[test]
    fn log_cursors_follow_files_and_reject_rewritten_history() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = root.join("z/writes.log");
        let next = root.join("a/writes.log");
        let mut logs = WriteLogs::default();
        let mut read = || logs.appended(root, |line, _| line.to_owned());
        fs::create_dir(root.join("z")).unwrap();
        fs::write(&first, "z2\nz1\n").unwrap();
        assert_eq!(read().unwrap(), ["z2", "z1"]);
        fs::create_dir(root.join("a")).unwrap();
        fs::write(&next, "a2\na1\n").unwrap();
        fs::write(&first, "z2\nz1\nz3\n").unwrap();
        assert_eq!(read().unwrap(), ["a2", "a1", "z3"]);
        assert!(read().unwrap().is_empty());
        for changed in ["a1\na2\n", "a2\n"] {
            fs::write(&next, changed).unwrap();
            assert!(read().unwrap_err().contains("truncated or rewritten"));
        }
        fs::remove_file(&next).unwrap();
        assert!(read().unwrap_err().contains("disappeared"));
    }
}
