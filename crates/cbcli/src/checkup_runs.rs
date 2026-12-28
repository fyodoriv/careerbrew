//! Per-machine checkup history. Only the result, timestamp and short repo heads go on disk.
use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, fs, io::Write, path::PathBuf, process::Command};

const USAGE: &str = "usage: checkup-runs last NAME [REPO ...] | record NAME RESULT [REPO ...]";

fn history(name: &str) -> Result<PathBuf, String> {
    if !(1..=60).contains(&name.len())
        || name.starts_with('-')
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("checkup name must use lowercase letters, digits, and dashes".into());
    }
    let state = env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/state")))
        .ok_or("no checkup state folder")?;
    Ok(state.join("checkups").join(format!("{name}.json")))
}

fn git(repo: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["-C", repo])
        .args(args)
        .output()
        .ok()?;
    let text = std::str::from_utf8(&output.stdout).ok()?.trim();
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}

fn checkout(repo: &str) -> Option<String> {
    PathBuf::from(git(repo, &["rev-parse", "--show-toplevel"]).unwrap_or_else(|| repo.to_owned()))
        .file_name()?
        .to_str()
        .map(str::to_owned)
}

fn commits(repos: &[String]) -> BTreeMap<String, String> {
    repos
        .iter()
        .filter_map(|repo| {
            let sha = git(repo, &["rev-parse", "--short", "HEAD"])?;
            Some((checkout(repo)?, sha))
        })
        .collect()
}

const DAMAGED: &str = "damaged checkup history: restore the JSON file from backup before recording";

fn valid_row(row: &Value) -> bool {
    row["finished_at"]
        .as_str()
        .and_then(careerbrew_vault::clock::aware_at)
        .is_some()
        && matches!(
            row["result"].as_str(),
            Some("green" | "degraded" | "blocked")
        )
        && row["commits"].as_object().is_some_and(|heads| {
            heads.values().all(|head| {
                head.as_str()
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
        })
}

fn read(path: &std::path::Path) -> Result<Option<Value>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("cannot read checkup history".into()),
    };
    let row: Value = serde_json::from_slice(&bytes).map_err(|_| DAMAGED)?;
    if !valid_row(&row)
        || row.get("previous").is_some_and(|rows| {
            !rows.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|item| valid_row(item) && item.get("previous").is_none())
            })
        })
    {
        return Err(DAMAGED.into());
    }
    Ok(Some(row))
}

fn record(name: &str, result: &str, repos: &[String]) -> Result<(), String> {
    if !matches!(result, "green" | "degraded" | "blocked") {
        return Err("result must be green, degraded, or blocked".into());
    }
    let path = history(name)?;
    let folder = path.parent().ok_or("no checkup folder")?;
    let stamp = careerbrew_reports::now()?
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Secs, false);
    let mut row = json!({"commits":commits(repos), "finished_at":stamp, "result":result});
    fs::create_dir_all(folder).map_err(|_| "cannot create checkup folder")?;
    // The file inode changes on rename. Lock the stable parent across read and replace.
    let lock = fs::File::open(folder).map_err(|_| "cannot open checkup folder")?;
    lock.lock().map_err(|_| "cannot lock checkup folder")?;
    if let Some(mut old) = read(&path)? {
        let mut previous = old
            .as_object_mut()
            .ok_or(DAMAGED)?
            .remove("previous")
            .unwrap_or_else(|| json!([]));
        previous.as_array_mut().ok_or(DAMAGED)?.push(old);
        row["previous"] = previous;
    }
    let mut file =
        tempfile::NamedTempFile::new_in(folder).map_err(|_| "cannot start checkup record")?;
    let text = careerbrew_vault::data::pretty_ascii_json(&row);
    writeln!(file, "{text}").map_err(|_| "cannot write checkup record")?;
    file.persist(path)
        .map_err(|_| "cannot save checkup record")?;
    Ok(())
}

fn last(name: &str, repos: &[String]) -> Result<(), String> {
    let Some(row) = history(name)
        .ok()
        .map(|path| read(&path))
        .transpose()?
        .flatten()
    else {
        println!("no earlier {name} checkup on this machine");
        return Ok(());
    };
    let stamp = row["finished_at"]
        .as_str()
        .and_then(careerbrew_vault::clock::aware_at)
        .ok_or("invalid checkup time")?;
    let local = stamp.with_timezone(&careerbrew_reports::local_tz()?);
    let result = row["result"].as_str().unwrap_or("?");
    println!(
        "last {name} checkup: {} ({result})",
        local.format("%a %b %-d %H:%M")
    );
    let heads = commits(repos);
    let saved: BTreeMap<_, _> = row["commits"].as_object().into_iter().flatten().collect();
    for (repo, value) in saved {
        let sha = value.as_str().ok_or("invalid saved commit")?;
        let count = repos
            .iter()
            .find(|r| checkout(r).as_ref() == Some(repo))
            .and_then(|path| git(path, &["rev-list", "--count", &format!("{sha}..HEAD")]));
        let tail = match count {
            Some(n) => format!(
                "{n} commit(s) since, now at {}",
                heads.get(repo).map_or("?", String::as_str)
            ),
            None => "not checked this time".into(),
        };
        println!("  {repo} at {sha}: {tail}");
    }
    Ok(())
}

/// The careerbrew checkout: this folder, else the one this program was built in.
fn checkout_root() -> Option<String> {
    // A symlink to the program still leads to its checkout.
    let exe = env::current_exe().and_then(fs::canonicalize).ok();
    env::current_dir()
        .ok()
        .iter()
        .map(PathBuf::as_path)
        .chain(exe.iter().flat_map(|exe| exe.ancestors()))
        .find(|folder| folder.join("crates/cbcli/Cargo.toml").is_file())?
        .to_str()
        .map(str::to_owned)
}

// Like os.path.abspath, collapse ".." before Git visits any path component.
// Canonicalizing would require every component to exist and follow symlinks.
fn repositories(args: &[String]) -> Result<Vec<String>, String> {
    let cwd = env::current_dir().map_err(|_| "cannot locate the caller's folder")?;
    let default = [".".to_owned()];
    let repos = if args.is_empty() { &default[..] } else { args };
    repos
        .iter()
        .map(|repo| {
            let mut path = PathBuf::new();
            for part in cwd.join(repo).components() {
                if part == std::path::Component::ParentDir {
                    path.pop();
                } else {
                    path.push(part);
                }
            }
            path.into_os_string()
                .into_string()
                .map_err(|_| "repository path is not UTF-8".to_owned())
        })
        .collect()
}

fn run(args: &[String]) -> Result<(), String> {
    // Use the same runtime home selection as the console script before
    // reading settings. The checkup runners start at the checkout root; a
    // plugin starts the built program from any folder (#1986).
    let caps = crate::events::Caps::from_env(|key| {
        env::var(key).ok().or_else(|| {
            (key == "CAREERBREW_NATIVE_REPO")
                .then(checkout_root)
                .flatten()
        })
    });
    env::set_var(
        "CAREERBREW_HOME",
        caps.home.ok_or(
            "cannot resolve checkup settings folder: run the program in the careerbrew checkout's target/release",
        )?,
    );

    match args {
        [cmd, name, rest @ ..] if cmd == "last" => last(name, &repositories(rest)?),
        [cmd, name, result, rest @ ..] if cmd == "record" => {
            record(name, result, &repositories(rest)?)
        }
        _ => Err(USAGE.into()),
    }
}

/// Run the installed command or the compatibility executable.
pub fn execute(args: &[String]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            if error == USAGE {
                2
            } else {
                1
            }
        }
    }
}
