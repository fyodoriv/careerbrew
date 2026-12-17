//! Hosted migration job selection, measurement records and artifact import.
use crate::measure::{Candidate, CANDIDATES};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
type Result<T> = std::result::Result<T, String>;
const RECORDS: [&str; 4] = ["baseline", "verify", "measure", "decide"];
const REGISTRY: &str = "xtask/src/measure.rs";
const WORKFLOW: &str = "migration-measure.yml";
const OS: &str = "macos-15";

fn valid(step: &str) -> bool {
    matches!(
        step.as_bytes(),
        [b'r', b'u', b's', b't', b'-', b'0'..=b'9', b'0'..=b'9']
            | [
                b'r',
                b'u',
                b's',
                b't',
                b'-',
                b'0'..=b'9',
                b'0'..=b'9',
                b'a'..=b'z'
            ]
    )
}
fn candidate(step: &str) -> Result<&'static Candidate> {
    CANDIDATES
        .iter()
        .find(|c| c.step == step)
        .ok_or_else(|| format!("step {step} has no registered Rust candidate in {REGISTRY}"))
}

#[derive(Serialize)]
struct Job<'a> {
    step: &'a str,
    os: &'a str,
    artifact: String,
}

fn matrix(wanted: &str, macos: &str) -> Result<()> {
    if !matches!(macos, "true" | "false") {
        return Err(format!(
            "matrix takes true or false for macOS (got: {macos})"
        ));
    }
    let steps: Vec<_> = if wanted.trim().is_empty() {
        CANDIDATES.iter().map(|c| c.step).collect()
    } else {
        wanted.split_whitespace().collect()
    };
    let mut jobs = vec![];
    for step in steps {
        if !valid(step) {
            return Err(format!("not a step id: {step}"));
        }
        candidate(step)?;
        let artifact = format!("migration-{step}");
        jobs.push(Job {
            step,
            os: "ubuntu-24.04",
            artifact: artifact.clone(),
        });
        if macos == "true" {
            jobs.push(Job {
                step,
                os: OS,
                artifact: format!("{artifact}-{OS}"),
            })
        }
    }
    if jobs.is_empty() {
        return Err("no step to measure".into());
    }
    println!("{{\"include\":{}}}", serde_json::to_string(&jobs).unwrap());
    Ok(())
}

fn summary(label: &str, dir: &Path) -> Result<bool> {
    let record = |name: &str| -> Result<Option<Value>> {
        let path = dir.join(format!("{name}.json"));
        if !path.exists() {
            return Ok(None);
        }
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map(Some)
            .map_err(|_| format!("invalid {name} record"))
    };
    let verify = match record("verify")? {
        None => "missing",
        Some(v) if v["passed"] == true => "pass",
        Some(v) if v["passed"] == false => "fail",
        _ => "unknown",
    };
    let decision = record("decide")?;
    let verdict = decision
        .as_ref()
        .map_or("missing", |v| v["decision"].as_str().unwrap_or("unknown"));
    let reasons = decision
        .as_ref()
        .and_then(|v| v["reasons"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(",");
    let suffix = if reasons.is_empty() {
        String::new()
    } else {
        format!(" reasons={reasons}")
    };
    println!("{label} verify={verify} decide={verdict}{suffix}");
    Ok(verify == "pass")
}

fn measure(root: &Path, step: &str, pairs: &str, out: &str) -> Result<bool> {
    if !valid(step) {
        return Err(format!("run needs a step id (got: {step})"));
    }
    let program = candidate(step)?.program;
    let count = pairs
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0 && !pairs.starts_with(['0', '+']))
        .ok_or_else(|| format!("run needs a positive number of pairs (got: {pairs})"))?;
    let dir = Path::new(out);
    if out.is_empty() {
        return Err("run needs an output folder".into());
    }
    if !dir.is_absolute() {
        return Err(format!("the output folder must be an absolute path: {out}"));
    }
    if dir.exists() || dir.is_symlink() {
        return Err(format!("the output folder must be new: {out}"));
    }
    let (profile, bin) = program
        .rsplit_once('/')
        .filter(|(p, b)| {
            matches!(*p, "target/debug" | "target/release")
                && !b.is_empty()
                && b.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        })
        .ok_or_else(|| format!("cannot read the candidate of {step} from {REGISTRY}"))?;
    fs::create_dir_all(dir.parent().unwrap())
        .and_then(|_| fs::create_dir(dir))
        .map_err(|e| e.to_string())?;
    let cargo = || {
        let mut cmd = Command::new("cargo");
        cmd.current_dir(root);
        cmd
    };
    let build = |cmd: &mut Command| cmd.status().is_ok_and(|s| s.success());
    if !build(cargo().args(["build", "--locked", "-p", "careerbrew-xtask"])) {
        return Ok(false);
    }
    let metadata = cargo()
        .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
        .output()
        .map_err(|e| e.to_string())?;
    if !metadata.status.success() {
        return Ok(false);
    }
    let info: Value =
        serde_json::from_slice(&metadata.stdout).map_err(|_| "invalid Cargo metadata")?;
    let package = info["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| {
            p["targets"].as_array().is_some_and(|ts| {
                ts.iter().any(|t| {
                    t["name"] == bin
                        && t["kind"]
                            .as_array()
                            .is_some_and(|k| k.iter().any(|kind| kind == "bin"))
                })
            })
        })
        .and_then(|p| p["name"].as_str())
        .ok_or_else(|| format!("no workspace package builds the bin {bin}"))?;
    let mut cmd = cargo();
    cmd.args(["build", "--locked"]);
    if profile == "target/release" {
        cmd.arg("--release");
    }
    if !build(cmd.args(["-p", package, "--bins"])) {
        return Ok(false);
    }
    if step == "rust-25" {
        // The web Actions cases use the CLI next to the candidate.
        let mut cli = cargo();
        cli.args(["build", "--locked"]);
        if profile == "target/release" {
            cli.arg("--release");
        }
        if !build(cli.args(["-p", "careerbrew-cli", "--bin", "careerbrew-native"])) {
            return Ok(false);
        }
    }
    let mut ok = true;
    let file = |name: &str| dir.join(format!("{name}.json"));
    for action in RECORDS {
        let mut cmd = cargo();
        cmd.args(["xtask", "migration", action, "--step", step]);
        if action == "decide" {
            if !RECORDS[..3].iter().all(|n| file(n).is_file()) {
                break;
            }
            for name in &RECORDS[..3] {
                cmd.arg(format!("--{name}")).arg(file(name));
            }
        } else {
            cmd.arg("--python").arg(root.join(".venv/bin/python"));
        }
        if action == "measure" {
            cmd.args(["--pairs", pairs]);
            if count < 30 {
                cmd.arg("--test-allow-few-pairs");
            }
        }
        let code = cmd
            .arg("--out")
            .arg(file(action))
            .status()
            .map_err(|e| e.to_string())?
            .code();
        ok &= code == Some(0) || (action == "decide" && code == Some(1));
    }
    Ok(summary(step, dir)? && ok && RECORDS.iter().all(|r| file(r).is_file()))
}

fn artifact(name: &str) -> Option<(&str, bool)> {
    let suffix = name.strip_prefix("migration-")?;
    let step = suffix.strip_suffix("-macos-15").unwrap_or(suffix);
    valid(step).then_some((step, step != suffix))
}

fn take(root: &Path, from: &Path, name: &str) -> Result<()> {
    let (step, mac) = artifact(name).ok_or_else(|| format!("refused artifact name: {name}"))?;
    if from.is_symlink() {
        return Err("refused symbolic link".into());
    }
    let mut records = BTreeMap::new();
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let file = path.file_name().unwrap().to_string_lossy();
        let key = file
            .strip_suffix(".json")
            .filter(|k| RECORDS.contains(k))
            .ok_or_else(|| format!("{name} holds an unexpected file: {file}"))?;
        if path.is_symlink() || !path.is_file() {
            return Err(format!(
                "{name} holds a file that is not a regular file: {file}"
            ));
        }
        records.insert(key.to_owned(), fs::read(&path).map_err(|e| e.to_string())?);
    }
    for key in RECORDS {
        let Some(bytes) = records.get(key) else {
            continue;
        };
        let row: Value = serde_json::from_slice(bytes).unwrap_or_default();
        if row["schema"] != format!("careerbrew-migration-{key}-v1") || row["step"] != step {
            return Err(format!(
                "{name}: {key}.json is not a {key} record of {step}"
            ));
        }
    }
    let mut dest = root.join(".metrics/migration").join(step);
    if mac {
        dest.push(OS)
    }
    if dest
        .ancestors()
        .take_while(|d| *d != root)
        .any(Path::is_symlink)
    {
        return Err("refused symbolic link in output path".into());
    }
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    for key in RECORDS {
        let path = dest.join(format!("{key}.json"));
        if let Some(bytes) = records.get(key) {
            let mut tmp = tempfile::NamedTempFile::new_in(&dest).map_err(|e| e.to_string())?;
            tmp.write_all(bytes).map_err(|e| e.to_string())?;
            tmp.persist(path).map_err(|e| e.to_string())?;
        } else if path.exists() || path.is_symlink() {
            fs::remove_file(path).map_err(|e| e.to_string())?
        }
    }
    let label = if mac {
        format!("{step} ({OS})")
    } else {
        step.to_owned()
    };
    summary(&label, &dest)?;
    Ok(())
}

fn download(id: &str, path: &Path) -> Result<()> {
    let problem = || format!("cannot read run {id}");
    let api = |args: &[&str]| -> Result<String> {
        let output = Command::new("gh")
            .arg("api")
            .args(args)
            .output()
            .map_err(|_| problem())?;
        if !output.status.success() {
            return Err(problem());
        }
        String::from_utf8(output.stdout).map_err(|_| problem())
    };
    let run = format!("repos/{{owner}}/{{repo}}/actions/runs/{id}");
    let origin = api(&[
        &run,
        "--jq",
        r#"[.path, .event, (.head_repository.full_name == .repository.full_name | tostring)] | join(" ")"#,
    ])?;
    if origin.trim() != format!(".github/workflows/{WORKFLOW} workflow_dispatch true") {
        return Err(format!("run {id} is not a measurement run of this repository (gh run list --workflow {WORKFLOW})"));
    }
    let names = api(&[
        &format!("{run}/artifacts"),
        "--paginate",
        "--jq",
        ".artifacts[] | select(.expired | not) | .name",
    ])?;
    for name in names.lines().filter(|s| artifact(s).is_some()) {
        if !Command::new("gh")
            .args(["run", "download", id, "--name", name, "--dir"])
            .arg(path.join(name))
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err(format!("cannot download {name} of run {id}"));
        }
    }
    Ok(())
}
fn fetch(root: &Path, dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Err(format!("no such folder: {}", dir.display()));
    }
    let mut paths = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    paths.sort_by_key(|e| e.file_name());
    let mut n = 0;
    for entry in paths {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        take(root, &path, &entry.file_name().to_string_lossy())?;
        n += 1;
    }
    if n == 0 {
        return Err("no migration record artifact found".into());
    }
    println!("migration-records: wrote {n} artifact(s) into .metrics/migration/");
    Ok(())
}
fn run(args: &[OsString]) -> Result<bool> {
    let args = args
        .iter()
        .map(|s| s.to_str().ok_or("expected UTF-8 arguments"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let root = std::env::var_os("MIGRATION_RECORDS_ROOT")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?);
    match args.as_slice(){
        ["steps"]=>for c in CANDIDATES{println!("{}",c.step)},
        ["matrix",rest @ ..] if rest.len()<=2=>matrix(rest.first().unwrap_or(&""),rest.get(1).unwrap_or(&"false"))?,
        ["run",step,pairs,dir]=>return measure(&root,step,pairs,dir),
        ["fetch","--dir",dir]=>fetch(&root,Path::new(dir))?,
        ["fetch",id] if !id.is_empty()&&id.bytes().all(|c|c.is_ascii_digit())=>{
            let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;
            download(id,tmp.path())?;
            fetch(&root,tmp.path())?;
        }
        ["fetch",..]=>return Err(format!("fetch needs a run id (gh run list --workflow {WORKFLOW}) or --dir <folder>")),
        _=>return Err("Usage: cargo xtask migration records steps | matrix [steps] [true|false] | run <step> <pairs> <dir> | fetch <run-id> | fetch --dir <folder>".into())
    }
    Ok(true)
}
pub fn command(args: &[OsString]) -> ExitCode {
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("migration-records: {reason}");
            ExitCode::from(2)
        }
    }
}
