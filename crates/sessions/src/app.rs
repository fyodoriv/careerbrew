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
                    read(&file, &mut out);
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

fn read(file: &Path, out: &mut BTreeSet<String>) {
    let mut bytes = Vec::new();
    if std::fs::File::open(file)
        .and_then(|open| open.take(MAX_BYTES).read_to_end(&mut bytes))
        .is_err()
    {
        return;
    }
    let Ok(record) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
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
