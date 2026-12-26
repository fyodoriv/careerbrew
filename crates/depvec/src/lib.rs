//! rust-01 dependency vectors: each vector set maps one vector (an op and an
//! input) to an output with maintained crates. The Python comparison left
//! with the measure harness (#2248).
//!
//! To add a set: a module here and one line in `SETS`.
pub mod calendar;
pub mod canon;
pub mod code_parse;
pub mod fernet;
pub mod fsrs_schedule;
pub mod json_yaml;
pub mod runtime;

use serde_json::{json, Value};

/// A vector set: its name and the function that runs one op on one input.
pub type Run = fn(&str, &Value) -> Result<Value, String>;

/// The registry: one line per vector set.
pub const SETS: &[(&str, Run)] = &[
    ("calendar", calendar::run),
    ("code-parse", code_parse::run),
    ("fernet", fernet::run),
    ("fsrs", fsrs_schedule::run),
    ("json-yaml", json_yaml::run),
    ("runtime", runtime::run),
];

/// Runs every vector of a fixture. A vector that fails gives `{"error":
/// true}`; the reason stays out of the output, since only the outcome is
/// compared.
pub fn run(set: &str, fixture: &Value) -> Result<Value, String> {
    let (_, run) = SETS
        .iter()
        .find(|(name, _)| *name == set)
        .ok_or("unknown vector set")?;
    let vectors = fixture["vectors"]
        .as_array()
        .ok_or("fixture has no vectors")?;
    let results = vectors
        .iter()
        .map(|vector| {
            let output = match vector["op"].as_str() {
                Some(op) => match run(op, &vector["input"]) {
                    Ok(value) => json!({"ok": value}),
                    Err(_) => json!({"error": true}),
                },
                None => json!({"error": true}),
            };
            json!({"id": vector["id"], "output": output})
        })
        .collect::<Vec<_>>();
    Ok(json!({"set": set, "results": results}))
}
