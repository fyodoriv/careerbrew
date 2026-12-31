//! Component-only plugin, machine, account and setup ports for rust-07.
//!
//! No production route selects this crate. Filesystem state is scoped to the
//! invocation's synthetic data root; credential values never enter reports.

pub mod cli;
pub mod entry;
pub mod leak_check;
pub mod machine;
pub mod oauth;
pub mod plugins;
pub mod preflight;
pub mod redaction;
pub mod scan;
pub mod synthetic;
pub mod team_settings;
pub mod value;
pub mod workflow;

/// Re-exported so the native CLI can build readiness facts without its own
/// copy of the dependency.
pub use serde_json;

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupError {
    pub class: &'static str,
    pub message: String,
}

impl SetupError {
    pub fn new(class: &'static str, message: impl Into<String>) -> Self {
        Self {
            class,
            message: message.into(),
        }
    }

    pub fn plugin(message: impl Into<String>) -> Self {
        Self::new("PluginError", message)
    }

    pub fn role(message: impl Into<String>) -> Self {
        Self::new("RoleError", message)
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    pub fn io() -> Self {
        Self::new("OSError", "setup file operation failed")
    }
}

impl From<std::io::Error> for SetupError {
    fn from(_: std::io::Error) -> Self {
        Self::io()
    }
}

impl From<careerbrew_vault::atomic::StoreError> for SetupError {
    fn from(_: careerbrew_vault::atomic::StoreError) -> Self {
        Self::new("StoreError", "encrypted store operation failed")
    }
}

impl From<careerbrew_vault::secrets::SecretError> for SetupError {
    fn from(error: careerbrew_vault::secrets::SecretError) -> Self {
        Self::new("SecretError", error.message)
    }
}

impl From<serde_json::Error> for SetupError {
    fn from(_: serde_json::Error) -> Self {
        Self::value("invalid JSON")
    }
}

impl From<careerbrew_vault::transfer::TransferError> for SetupError {
    fn from(error: careerbrew_vault::transfer::TransferError) -> Self {
        Self::new(error.class, error.message)
    }
}

pub type Result<T> = std::result::Result<T, SetupError>;

pub fn context() -> Result<careerbrew_vault::transfer::Context> {
    Ok(careerbrew_vault::transfer::Context::from_env()?)
}

pub fn expand_user(path: &Path, home: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        home.to_path_buf()
    } else if let Some(rest) = text.strip_prefix("~/") {
        home.join(rest)
    } else {
        path.to_path_buf()
    }
}

/// The folder of an agent that this machine uses, else `None`. agentbrew's
/// state decides first: `detected: false` wins over a leftover folder, and its
/// `skillsDir` or `commandsDir` names a folder of the owner's choice.
pub fn agent_root(
    state: &serde_json::Value,
    home: &Path,
    name: &str,
    folder: &str,
) -> Option<PathBuf> {
    let agent = state["agents"]
        .as_array()
        .and_then(|rows| rows.iter().rev().find(|row| row["name"] == name))
        .unwrap_or(&serde_json::Value::Null);
    if agent["detected"] == false {
        return None;
    }
    let root = ["skillsDir", "commandsDir"]
        .iter()
        .filter_map(|key| agent[key].as_str())
        .find(|s| !s.is_empty())
        .map(|s| {
            let dir = s
                .strip_prefix("~/")
                .map_or_else(|| PathBuf::from(s), |rel| home.join(rel));
            dir.parent().unwrap_or(Path::new(".")).to_owned()
        })
        .unwrap_or_else(|| home.join(folder));
    (root.is_dir() || agent["detected"] == true).then_some(root)
}

pub fn resolved(path: &Path) -> PathBuf {
    if path.exists() || path.is_symlink() {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    } else if let Some(parent) = path.parent() {
        let base = resolved(parent);
        base.join(path.file_name().unwrap_or_default())
    } else {
        path.to_path_buf()
    }
}

pub fn inside(path: &Path, root: &Path) -> bool {
    resolved(path).starts_with(resolved(root))
}
