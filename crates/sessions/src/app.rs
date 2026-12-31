//! The desktop app's session records (#60): which sessions the owner archived
//! there. An archived session skips `work session end`, so nothing else checks
//! that it wrote a handoff. Only the ids and the archive flag are read.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const FOLDER: &str = "Library/Application Support/Claude/claude-code-sessions";
const MAX_BYTES: u64 = 4 << 20;

/// Both ids of each archived app session. No app or an unreadable record
/// marks nothing.
pub fn archived() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for file in records() {
        read(&file, &mut out);
    }
    out
}

const TOOLS: [&str; 2] = ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"];

/// The ids of the calling session, the one to use first: the app's `local_`
/// id when a record names this session, then the agent tool's own id.
/// Empty unless exactly one valid id is known: a nested agent inherits the
/// variables of its parent, and a wrong name is worse than none.
pub fn calling() -> Vec<String> {
    let valid = |id: &str| crate::sessions::check_id(id).is_ok_and(|checked| checked == id);
    // Orca names the wrapper, not the tool. Only use it as a fallback.
    let mut env = BTreeSet::new();
    for name in TOOLS.into_iter().chain(["ORCA_AGENT_SESSION_ID"]) {
        if name == "ORCA_AGENT_SESSION_ID" && !env.is_empty() {
            break;
        }
        if let Some(id) = std::env::var_os(name).filter(|id| !id.is_empty()) {
            let Ok(id) = id.into_string() else {
                return Vec::new();
            };
            env.insert(id);
        }
    }
    // A damaged id may be the caller's own: then the other one is a parent's.
    let Some(cli) = env
        .first()
        .filter(|_| env.len() == 1 && env.iter().all(|id| valid(id)))
    else {
        return Vec::new();
    };
    let apps: BTreeSet<String> = records()
        .iter()
        .filter_map(|file| parse(file))
        .filter(|record| record["cliSessionId"].as_str() == Some(cli.as_str()))
        .filter_map(|record| record["sessionId"].as_str().map(str::to_owned))
        .filter(|id| valid(id))
        .collect();
    if apps.len() > 1 {
        return Vec::new();
    }
    apps.into_iter().chain([cli.clone()]).collect()
}

fn records() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Some(home) = std::env::var_os("HOME") else {
        return out;
    };
    // <folder>/<account>/<organization>/local_<id>.json
    for account in entries(&Path::new(&home).join(FOLDER)) {
        for organization in entries(&account) {
            for file in entries(&organization) {
                let named = file
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("local_") && name.ends_with(".json"));
                if named {
                    out.push(file);
                }
            }
        }
    }
    out
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect()
}

fn parse(file: &Path) -> Option<serde_json::Value> {
    let mut bytes = Vec::new();
    if std::fs::File::open(file)
        .and_then(|open| open.take(MAX_BYTES).read_to_end(&mut bytes))
        .is_err()
    {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn read(file: &Path, out: &mut BTreeSet<String>) {
    let Some(record) = parse(file) else {
        return;
    };
    if record["isArchived"] != true {
        return;
    }
    for key in ["sessionId", "cliSessionId"] {
        if let Some(id) = record[key].as_str().filter(|id| !id.is_empty()) {
            out.insert(id.to_owned());
        }
    }
}
