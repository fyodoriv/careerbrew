//! #199: a career-coach session is not done while its page is older than the
//! last evidence or top-action change. Off until the person sets the page id
//! and its source file. The messages name no path, title or id.

use super::rust14::{read_yaml, string};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The project whose sessions this check guards.
pub(super) const SESSION: &str = "career-coach";

const FIX: &str = "publish the page again, then run \
    `careerbrew config set coach_published_at \"$(date -u +%Y-%m-%dT%H:%M:%SZ)\"`";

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
    let Some(action) = changed(&path_of(root, source)) else {
        return Some("the file in coach_source_file cannot be read".into());
    };
    let Ok(published) = chrono::DateTime::parse_from_rfc3339(value("coach_published_at")) else {
        return Some(format!("the page has no publish time: {FIX}"));
    };
    let published = published.timestamp();
    let what = if action > published {
        "top action"
    } else if changed(&root.join("work/evidence.jsonl")).is_some_and(|at| at > published) {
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

/// Modification time in whole seconds since 1970.
fn changed(path: &Path) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(at.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// The reason to refuse `work session end`: it targets a live career-coach
/// session and the page is out of date.
pub(super) fn blocks_end(root: &Path, id: &str, every: bool) -> Option<String> {
    let state = careerbrew_sessions::sessions::load(root).ok()?;
    let text = |row: &serde_json::Value, key| row[key].as_str().unwrap_or("").to_owned();
    state["sessions"].as_array()?.iter().find(|row| {
        text(row, "ended").is_empty()
            && text(row, "project") == SESSION
            && (every || id == SESSION || text(row, "id") == id)
    })?;
    stale(root)
}
