//! #199: a career-coach session is not done while its page is older than the
//! last evidence or top-action change. Off until the person sets the page id
//! and its source file. The messages name no path, title or id.

use super::rust14::{read_yaml, string};
use careerbrew_sessions::sessions;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The project whose sessions this check guards.
pub(super) const SESSION: &str = "career-coach";

const FIX: &str = "publish the page again, then run \
    `careerbrew config set coach_published_at \
    \"$(date -u +%Y-%m-%dT%H:%M:%SZ) <coach_page_id>\"`";

/// Why the page is out of date, or `None` when it is current or the check is off.
pub(super) fn stale(root: &Path) -> Option<String> {
    let settings = read_yaml(root, "settings.yaml")?;
    let value = |key| string(&settings, key).unwrap_or("").trim();
    let (page, source) = (value("coach_page_id"), value("coach_source_file"));
    if page.is_empty() && source.is_empty() {
        return None;
    }
    if page.is_empty() || source.is_empty() {
        return Some(
            "set both coach_page_id and coach_source_file with `careerbrew config set`, \
             or neither"
                .into(),
        );
    }
    let Ok(action) = changed(&path_of(root, source)) else {
        return Some("the file in coach_source_file cannot be read".into());
    };
    // "<time> <page id>": the time belongs to one page.
    let record = value("coach_published_at");
    let (at, of) = record.split_once(' ').unwrap_or((record, ""));
    let Some(published) = careerbrew_vault::clock::aware_at(at) else {
        return Some(format!("the page has no publish time: {FIX}"));
    };
    if of.trim() != page {
        return Some(format!("the publish time is not for this page: {FIX}"));
    }
    let published = published.timestamp();
    // Whole seconds: a change in the publish second may be later than it.
    let evidence = match changed(&root.join("work/evidence.jsonl")) {
        Ok(at) => at >= published,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(_) => return Some("the evidence log cannot be read".into()),
    };
    let what = if action >= published {
        "top action"
    } else if evidence {
        "evidence"
    } else {
        return None;
    };
    Some(format!("{what} changed after the last publish: {FIX}"))
}

fn path_of(root: &Path, source: &str) -> PathBuf {
    match (source.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => root.join(source),
    }
}

/// Modification time, in whole seconds since 1970, of a file that can be read.
fn changed(path: &Path) -> Result<i64, Error> {
    let meta = std::fs::metadata(path)?;
    // Checked before the open: an open of a pipe would wait.
    if !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    std::fs::File::open(path)?;
    let at = meta.modified()?.duration_since(UNIX_EPOCH);
    at.ok()
        .and_then(|at| i64::try_from(at.as_secs()).ok())
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

/// The targeted career-coach sessions that may not end, and why. The target
/// resolves as `end` resolves it: an exact session id wins over a project.
pub(super) fn held(root: &Path, id: &str, every: bool) -> Option<(Vec<String>, String)> {
    let state = sessions::load(root).ok()?;
    let open = |row: &&serde_json::Value| row["ended"].as_str().unwrap_or("").is_empty();
    let rows: Vec<_> = if every {
        // As in `end --all`: a saved empty id holds nothing up (#49).
        let named = |row: &&serde_json::Value| row["id"] != sessions::EMPTY_ID;
        let all = state["sessions"].as_array()?.iter();
        all.filter(open).filter(named).collect()
    } else {
        sessions::find(&state, id, true).into_iter().collect()
    };
    let ids: Vec<String> = rows
        .iter()
        .filter(|row| row["project"] == SESSION)
        .map(|row| row["id"].as_str().unwrap_or("").to_owned())
        .collect();
    if ids.is_empty() {
        return None;
    }
    Some((ids, stale(root)?))
}
