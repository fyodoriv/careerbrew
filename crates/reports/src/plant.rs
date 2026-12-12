//! Test-only planted defects for the rust-24 differential gate (issue #349).
//!
//! Scope: process. Only the synthetic component (`synthetic::run_all`) sets
//! it, from its own rust-24 plant environment value, before any
//! case runs; nothing clears it, and it ends with the process. Shipped code
//! reads no environment for it, so a production route always sees `None`.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plant {
    /// `repo_health` skips writing `daily.json`.
    Missing,
    /// `repo_health` writes an extra `extra.json`.
    Extra,
    /// `telemetry::string_ok` keeps a value for an unknown key.
    Allowlist,
}

static PLANT: AtomicU8 = AtomicU8::new(0);

/// Turn on one planted defect for this process (synthetic driver only).
pub fn set_from_env_value(value: &str) {
    let code = match value {
        "missing" => 1,
        "extra" => 2,
        "allowlist" => 3,
        _ => 0,
    };
    PLANT.store(code, Ordering::SeqCst);
}

/// The planted defect in effect, or `None` (always `None` outside the driver).
pub fn current() -> Option<Plant> {
    match PLANT.load(Ordering::SeqCst) {
        1 => Some(Plant::Missing),
        2 => Some(Plant::Extra),
        3 => Some(Plant::Allowlist),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_key_never_leaves_without_the_driver() {
        assert_eq!(current(), None);
        assert_eq!(crate::telemetry::string_ok("unknown_key", "value"), None);
    }
}
