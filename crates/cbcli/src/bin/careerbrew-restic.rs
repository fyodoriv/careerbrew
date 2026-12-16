//! Snapshot operations for the Python CLI after its machine and plugin policy checks.
use careerbrew_vault::restic::{snapshot_reference, Repository};
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::path::Path;

fn run(args: &[String]) -> Result<Value, String> {
    let ctx = Context::from_env().map_err(|e| e.message)?;
    let [operation, target, rest @ ..] = args else {
        return Err("missing snapshot operation or path".into());
    };
    let target = Path::new(target);
    let open = |path: &Path| {
        Repository::installed(path, &ctx.key_file)
            .map_err(|_| "check the restic installation, repository and key file".to_owned())
    };
    match (operation.as_str(), rest) {
        ("create", []) => {
            let policy = careerbrew_setup::plugins::effective_policy()
                .map_err(|_| "could not read backup target policy")?;
            let allowed = &policy["backup_targets"];
            if !ctx
                .targets()
                .map_err(|e| e.message)?
                .contains(&target.to_owned())
                || !(allowed.is_null()
                    || allowed.as_array().is_some_and(|paths| {
                        paths
                            .iter()
                            .any(|p| p.as_str().map(Path::new) == Some(target))
                    }))
            {
                return Err("backup target refused by policy".into());
            }
            let repo = open(target)?;
            let id = repo.backup(&ctx.root).map_err(|_| "restic backup failed")?;
            repo.verify_and_retain(&id, &std::env::temp_dir())
                .map_err(|_| "restic verification or retention failed")?;
            Ok(json!(id))
        }
        ("latest", []) => Ok(json!(open(target)?
            .latest()
            .map_err(|_| "could not list snapshots")?
            .map(|(time, id)| (time.timestamp(), time.timestamp_subsec_nanos(), id)))),
        ("verify", []) => {
            let (repo, id) = snapshot_reference(target).ok_or("invalid snapshot reference")?;
            Ok(json!(open(repo)?
                .verify(id, &std::env::temp_dir())
                .map_err(|_| "restic verification failed")?))
        }
        ("restore", [dest]) if snapshot_reference(target).is_some() => {
            let count = ctx
                .restore_count(target, Path::new(dest))
                .map_err(|e| e.message)?;
            Ok(json!(count))
        }
        _ => Err("invalid snapshot operation".into()),
    }
}

fn main() -> std::process::ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(value) => {
            println!("{value}");
            std::process::ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            std::process::ExitCode::FAILURE
        }
    }
}
