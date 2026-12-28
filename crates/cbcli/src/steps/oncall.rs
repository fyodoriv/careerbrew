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

/// The cached answer while it is fresh.
fn cached(root: &Path, now: i64) -> Option<bool> {
    let text = careerbrew_workday::read_text(root, CACHE_FILE).ok()??;
    let kept: Value = serde_json::from_str(&text).ok()?;
    let age = now - kept["at"].as_i64()?;
    let fresh = (0..CACHE_SECONDS).contains(&age);
    kept["on_call"].as_bool().filter(|_| fresh)
}

/// Whether the connector's user is on a schedule now. None says nothing about
/// the schedule: no connector, or a read that failed.
pub(super) fn pagerduty(
    root: &Path,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<bool> {
    let now = careerbrew_workday::now().timestamp();
    if let Some(known) = cached(root, now) {
        return Some(known);
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let (_, connector) = evidence_sources(root, &vault.store(), plugins)?
        .into_iter()
        .find(|(_, source)| {
            get(source, "kind")
                .is_some_and(|kind| matches!(kind, Canon::Str(kind) if kind == "pagerduty"))
        })?;
    let mut conn = super::rust29b_connectors::Conn::new()?;
    crate::handover::program_started();
    let on_call = conn.on_call(&connector).ok()?;
    // A failed save only costs the next run one more read.
    let kept = json!({"at": now, "on_call": on_call});
    let _ = careerbrew_workday::write_text(root, CACHE_FILE, &kept.to_string());
    Some(on_call)
}
