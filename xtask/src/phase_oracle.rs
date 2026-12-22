//! The per-case oracle for stateful component verification. Each step owns one
//! fresh home. The candidate must reproduce every intermediate state.
use crate::{baseline, capture_actions};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

pub(crate) const PIN: &str = "89c48ca85c8a4aeba941dec3a5a2c2deaca386c9";
const FILE: &str = "xtask/tests/fixtures/oracle/verify.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Phase {
    pub id: String,
    pub ran: bool,
    pub stdout_sha256: String,
    pub writes: BTreeMap<String, String>,
    pub counts: BTreeMap<String, u64>,
    pub operations: Vec<String>,
    pub leaked: bool,
    // Only the native duplicate-write control uses this diagnostic.
    #[serde(skip)]
    pub error_class: String,
}

type Run = fn(&Path, &Path, bool, Option<&str>) -> Result<Vec<Phase>, String>;

#[derive(Serialize, Deserialize)]
struct Suite {
    revision: String,
    steps: BTreeMap<String, Step>,
}

#[derive(Serialize, Deserialize)]
struct Step {
    start: String,
    cases: Vec<Phase>,
}

// The comparator needs the complete tree after each phase. Store only
// changes from the preceding phase so each file appears once per write.
const REMOVED: &str = "<removed>";

#[cfg(test)]
fn changes(cases: &mut [Phase]) {
    let mut previous = BTreeMap::<String, String>::new();
    for phase in cases {
        let current = phase.writes.clone();
        assert!(current.values().all(|entry| entry != REMOVED));
        phase
            .writes
            .retain(|path, value| previous.get(path) != Some(value));
        for path in previous.keys().filter(|path| !current.contains_key(*path)) {
            phase.writes.insert(path.clone(), REMOVED.into());
        }
        previous = current;
    }
}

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

pub(crate) fn environment(
    root: &Path,
    home: &Path,
    id: &str,
    native: bool,
) -> Result<BTreeMap<String, String>, String> {
    let mut env = capture_actions::owned_environment(root, home)?;
    // The reference always uses UTC. Exercise the native candidate in
    // the caller's zone even though each component clears its environment.
    let zone = if native {
        std::env::var("TZ").ok()
    } else {
        None
    };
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

fn signature(root: &Path, id: &str, ids: &[&str]) -> Result<String, String> {
    let step = baseline::step(id)?;
    let mut files = BTreeMap::new();
    for name in step
        .sources
        .iter()
        .filter(|path| {
            !path.ends_with(".rs")
                && !matches!(path.rsplit('/').next(), Some("Cargo.toml" | "Cargo.lock"))
        })
        .chain(step.fixtures)
    {
        let bytes = fs::read(root.join(name)).map_err(|_| format!("missing {id} input {name}"))?;
        files.insert(*name, capture_actions::digest(&bytes));
    }
    let tmp = tempfile::tempdir().map_err(|_| "cannot stage the phase environment")?;
    let home = tmp.path().join("owned");
    let mut env = environment(root, &home, id, false)?;
    for value in env.values_mut() {
        *value = value
            .replace(home.to_string_lossy().as_ref(), "<owned>")
            .replace(root.to_string_lossy().as_ref(), "<repo>");
    }
    let input = serde_json::json!([id, step.oracle, "--case", ids, files, env]);
    Ok(capture_actions::digest(input.to_string().as_bytes()))
}

fn validate(step: &Step, start: &str, ids: &[&str]) -> Result<(), String> {
    if step.start != start
        || ids.is_empty()
        || !step
            .cases
            .iter()
            .map(|phase| phase.id.as_str())
            .eq(ids.iter().copied())
    {
        return Err("stale verification inputs or case order, record again".into());
    }
    if step.cases.iter().any(|phase| !phase.ran || phase.leaked) {
        return Err("failed or leaking reference, verify refused".into());
    }
    Ok(())
}

pub(crate) fn reference(
    root: &Path,
    id: &str,
    ids: &[&str],
    python: Option<&Path>,
    run: Run,
) -> Result<Vec<Phase>, String> {
    if let Some(python) = python {
        return run(root, python, false, None);
    }
    let mut suite: Suite = serde_json::from_slice(
        &fs::read(root.join(FILE)).map_err(|_| "missing verification records")?,
    )
    .map_err(|_| "invalid verification records")?;
    if suite.revision != PIN {
        return Err("stale verification revision, record again".into());
    }
    let mut step = suite
        .steps
        .remove(id)
        .ok_or_else(|| format!("no recording for {id}, supply --python"))?;
    validate(&step, &signature(root, id, ids)?, ids)?;
    expand(&mut step.cases)?;
    Ok(step.cases)
}

#[test]
#[ignore = "scripts/component-oracle.sh record-verify supplies the pinned tree"]
fn record() {
    let source = std::env::var_os("CB_PHASE_RECORD").unwrap();
    let root = Path::new(&source);
    assert_eq!(
        fs::read_to_string(root.join("revision")).unwrap().trim(),
        PIN
    );
    let python = root.join(".venv/bin/python");
    let mut steps = BTreeMap::new();
    let mut add = |id: &str, ids: &[&str], run: Run| {
        let start = signature(root, id, ids).unwrap();
        let cases = run(root, &python, false, None).unwrap();
        let mut step = Step { start, cases };
        validate(&step, &signature(root, id, ids).unwrap(), ids)
            .unwrap_or_else(|err| panic!("{id}: {err}"));
        let expected = serde_json::to_vec(&step).unwrap();
        changes(&mut step.cases);
        let mut replay: Step =
            serde_json::from_value(serde_json::to_value(&step).unwrap()).unwrap();
        expand(&mut replay.cases).unwrap();
        assert!(
            serde_json::to_vec(&replay).unwrap() == expected,
            "{id} lost a file change"
        );
        assert!(steps.insert(id.to_owned(), step).is_none());
    };
    macro_rules! capture {
        ($id:literal, $module:ident) => {
            add(
                $id,
                crate::$module::CASE_IDS,
                crate::$module::component_side,
            )
        };
    }
    capture!("rust-07", rust07);
    capture!("rust-08", rust08);
    capture!("rust-09", rust09);
    capture!("rust-10", rust10);
    capture!("rust-14", rust14);
    capture!("rust-15", rust15);
    capture!("rust-16", rust16);
    capture!("rust-17", rust17);
    capture!("rust-18", rust18);
    capture!("rust-21", rust21);
    let suite = Suite {
        revision: PIN.into(),
        steps,
    };
    fs::write(
        root.join("verify.json"),
        serde_json::to_string_pretty(&suite).unwrap() + "\n",
    )
    .unwrap();
}

#[test]
fn verification_rejects_stale_and_unused_cases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut suite: Suite = serde_json::from_slice(&fs::read(root.join(FILE)).unwrap()).unwrap();
    let step = suite.steps.get_mut("rust-07").unwrap();
    let ids = crate::rust07::CASE_IDS;
    let signature = signature(root, "rust-07", ids).unwrap();
    validate(step, &signature, ids).unwrap();
    assert!(validate(step, "changed", ids).is_err());
    assert!(validate(step, &signature, &ids[1..]).is_err());
    step.cases.swap(0, 1);
    assert!(validate(step, &signature, ids).is_err());
    step.cases.swap(0, 1);
    step.cases[0].leaked = true;
    assert!(validate(step, &signature, ids).is_err());
}

#[test]
fn non_code_sources_invalidate_the_reference() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for (id, ids, changed) in [
        (
            "rust-18",
            crate::rust18::CASE_IDS,
            "knowledge/ladders/generic-swe.yaml",
        ),
        ("rust-15", crate::rust15::CASE_IDS, "Agentfile.yaml"),
        ("rust-15", crate::rust15::CASE_IDS, "commands/work.md"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let step = baseline::step(id).unwrap();
        for name in step.sources.iter().chain(step.fixtures) {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(root.join(name), path).unwrap();
        }
        let sign = || signature(dir.path(), id, ids).unwrap();
        let original = sign();
        fs::write(dir.path().join(changed), "changed").unwrap();
        assert_ne!(original, sign(), "stale {changed} accepted");
    }
}
