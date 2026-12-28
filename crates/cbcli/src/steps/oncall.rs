//! The built-in `check: pagerduty` of `oncall.yaml` (issue #35). It reads the
//! current on-call schedule with the owner's PagerDuty connector. Off unless
//! the owner writes that line: any other `check:` is still their command.

use super::rust14::get;
use super::rust28b2_collect::evidence_sources;
use careerbrew_vault::canon::Canon;
use serde_json::{json, Value};
use std::path::Path;

/// The last answer. An unread schedule is never kept.
const CACHE_FILE: &str = "work/oncall-cache.json";
const CACHE_SECONDS: i64 = 300;

/// A plugin refresh rewrites the install lock even when the origin and row
/// stay the same. Keep only file times, never connector values.
fn mark(root: &Path, origin: &str, row: usize) -> String {
    let written = |file| {
        std::fs::metadata(file)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |at| at.as_nanos())
    };
    if origin != "user" {
        let installed = written(careerbrew_setup::plugins::lock_path(root));
        return format!("{origin}/{row} installed {installed}");
    }
    let [sources, connectors] =
        ["work/sources.yaml", "work/connectors.yaml"].map(|file| written(root.join(file)));
    format!("{origin}/{row} {sources} {connectors}")
}

/// The cached answer of this connector while it is fresh.
fn cached(root: &Path, now: i64, mark: &str) -> Option<bool> {
    let text = careerbrew_workday::read_text(root, CACHE_FILE).ok()??;
    let kept: Value = serde_json::from_str(&text).ok()?;
    let age = now - kept["at"].as_i64()?;
    let fresh = (0..CACHE_SECONDS).contains(&age);
    let same = kept["connector"].as_str() == Some(mark);
    kept["on_call"].as_bool().filter(|_| fresh && same)
}

/// Whether the connector's user is on a schedule now. None says nothing about
/// the schedule: no connector, or a read that failed.
pub(super) fn pagerduty(
    root: &Path,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<bool> {
    let now = careerbrew_workday::now().timestamp();
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let (row, (origin, connector)) = evidence_sources(root, &vault.store(), plugins)?
        .into_iter()
        .enumerate()
        .find(|(_, (_, source))| {
            get(source, "kind")
                .is_some_and(|kind| matches!(kind, Canon::Str(kind) if kind == "pagerduty"))
        })?;
    // An environment reference can change between invocations without a file edit.
    if matches!(get(&connector, "token"), Some(Canon::Str(s)) if s.starts_with("env:")) {
        let mut conn = super::rust29b_connectors::Conn::new(root)?;
        crate::handover::program_started();
        return conn.on_call(&connector).ok();
    }
    let mark = mark(root, &origin, row);
    if let Some(known) = cached(root, now, &mark) {
        return Some(known);
    }
    let mut conn = super::rust29b_connectors::Conn::new(root)?;
    crate::handover::program_started();
    let on_call = conn.on_call(&connector).ok()?;
    // A failed save only costs the next run one more read.
    let kept = json!({"at": now, "connector": mark, "on_call": on_call});
    let _ = careerbrew_workday::write_text(root, CACHE_FILE, &kept.to_string());
    Some(on_call)
}
