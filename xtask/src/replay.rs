//! `replay --step <id> --candidate <path> --out <new-file> [--plant <name>]`:
//! run one component binary through its phases and compare them with the
//! answers recorded from the frozen Python tree. No Python runs here.
//! Exit 0 when every phase matches, 1 on a difference or a refusal, 2 on usage.

mod oracle;
mod promo_labels;
mod question_hours;
mod receipts;
mod run;
mod rust07;
mod rust08;
mod rust09;
mod rust10;
mod rust14;
mod rust15;
mod rust16;
mod rust17;
mod rust18;
mod rust21;

use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// A folder name under the scratch home that holds no Python.
const NO_PYTHON_HOME: &str = "no-python";

const USAGE: &str =
    "usage: cargo xtask replay --step <id> --candidate <absolute-path> --out <new-file> [--plant <name>]";

/// Running violation counts.
#[derive(Default)]
struct Violations {
    contract: u64,
    privacy: u64,
    authorization: u64,
    role: u64,
    side_effect: u64,
    missing_writes: u64,
    duplicate_writes: u64,
}

impl Violations {
    fn counts(&self) -> [(&'static str, u64); 7] {
        [
            ("contract", self.contract),
            ("privacy", self.privacy),
            ("authorization", self.authorization),
            ("role", self.role),
            ("side_effect", self.side_effect),
            ("missing_writes", self.missing_writes),
            ("duplicate_writes", self.duplicate_writes),
        ]
    }
}

type Cases = fn(&Path, &Path, Option<&str>, &mut Vec<Value>, &mut Violations) -> Result<(), String>;

fn step(id: &str) -> Option<Cases> {
    Some(match id {
        "rust-07" => rust07::component_cases,
        "rust-08" => rust08::component_cases,
        "rust-09" => rust09::component_cases,
        "rust-10" => rust10::component_cases,
        "rust-14" => rust14::component_cases,
        "rust-15" => rust15::component_cases,
        "rust-16" => rust16::component_cases,
        "rust-17" => rust17::component_cases,
        "rust-18" => rust18::component_cases,
        "rust-21" => rust21::component_cases,
        _ => return None,
    })
}

fn record(root: &Path, id: &str, candidate: &Path, plant: Option<&str>) -> Result<Value, String> {
    let cases_of = step(id).ok_or_else(|| format!("no recorded phases for {id}"))?;
    if !candidate.is_absolute() || !candidate.is_file() {
        return Err("the candidate binary does not exist".into());
    }
    let mut cases = Vec::new();
    let mut violations = Violations::default();
    cases_of(root, candidate, plant, &mut cases, &mut violations)?;
    let failed = cases
        .iter()
        .filter(|case| case["passed"] != true)
        .filter_map(|case| case["case"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let counts = violations.counts();
    let clean = counts.iter().all(|(_, count)| *count == 0);
    Ok(json!({
        "step": id,
        "oracle_revision": oracle::PIN,
        "case_count": cases.len(),
        "failed_cases": failed,
        "passed": failed.is_empty() && clean,
        "violations": counts.into_iter().map(|(name, count)| (name.to_owned(), json!(count))).collect::<serde_json::Map<_, _>>(),
        "cases": cases,
    }))
}

pub(crate) fn command(args: &[OsString]) -> ExitCode {
    let (mut id, mut candidate, mut out, mut plant) = (None, None, None, None);
    for pair in args.chunks(2) {
        let [flag, value] = pair else {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        };
        let slot = match flag.to_str() {
            Some("--step") => &mut id,
            Some("--candidate") => &mut candidate,
            Some("--out") => &mut out,
            // Test-only: a defect the candidate plants in itself.
            Some("--plant") => &mut plant,
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        };
        if slot.replace(value.clone()).is_some() {
            eprintln!("replay: a flag is repeated");
            return ExitCode::from(2);
        }
    }
    let (Some(id), Some(candidate), Some(out)) = (id, candidate, out) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent() else {
        return ExitCode::from(2);
    };
    let id = id.to_string_lossy().into_owned();
    let plant = plant.as_ref().and_then(|name| name.to_str());
    let written = record(root, &id, Path::new(&candidate), plant).and_then(|record| {
        std::fs::File::create_new(PathBuf::from(&out))
            .and_then(|mut file| writeln!(file, "{record}"))
            .map_err(|_| "cannot write a new record file".to_owned())
            .map(|()| record)
    });
    match written {
        Ok(record) => {
            println!(
                "replay: step={id} cases={} failed={}",
                record["case_count"], record["failed_cases"]
            );
            if record["passed"] == true {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(reason) => {
            eprintln!("replay: {reason}");
            ExitCode::FAILURE
        }
    }
}
