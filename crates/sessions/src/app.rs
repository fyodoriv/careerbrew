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

/// The variables that hold the calling agent's session id, best first.
const CALLER: [&str; 3] = [
    "CLAUDE_CODE_SESSION_ID",
    "CODEX_THREAD_ID",
    "ORCA_AGENT_SESSION_ID",
];

/// The ids of the calling session, the one to use first: the app's `local_`
/// id when a record names this session, then the agent tool's own ids.
/// None outside an agent session.
pub fn calling() -> Vec<String> {
    let mut ids: Vec<String> = CALLER
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .filter(|id| !id.is_empty())
        .collect();
    if ids.is_empty() {
        return ids;
    }
    let app = records().iter().find_map(|file| {
        let record = parse(file)?;
        let cli = record["cliSessionId"].as_str()?;
        if !ids.iter().any(|id| id == cli) {
            return None;
        }
        record["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    });
    if let Some(app) = app {
        ids.insert(0, app);
    }
    ids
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
