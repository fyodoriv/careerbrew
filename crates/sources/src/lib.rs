//! Component-only HTTP sources, calendar and mail ports for rust-08.
//!
//! Two parts reach the network: `net` (rust-29b), the one HTTPS GET of the
//! native `work collect` connector readers, and `transport` (#1281), which the
//! work feed's readers use. Other reads use invocation-owned recorded
//! fixtures; credential values never enter differential reports.

pub mod calendar;
pub mod cli;
pub mod connectors;
pub mod http;
pub mod leetcode;
pub mod mail;
pub mod net;
mod odd_host;
mod proxy_send;
pub mod synthetic;
pub mod transport;
mod windows_zones;

use careerbrew_setup::value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceError {
    pub class: &'static str,
    pub message: String,
    /// Received HTTP status, including a redirect blocked by local policy.
    pub status: Option<u16>,
    /// Numeric Retry-After on a rate-limited POST, scoped to this response.
    pub retry_after_seconds: Option<u64>,
}

impl SourceError {
    /// Callers that distinguish a server rejection from a local refusal
    /// must keep reporting the policy reason for the latter.
    pub fn http_error_status(&self) -> Option<u16> {
        self.status.filter(|_| self.class == "HTTPError")
    }

    pub(crate) fn with_status(mut self, code: u16) -> Self {
        self.status = Some(code);
        self
    }

    pub fn new(class: &'static str, message: impl Into<String>) -> Self {
        Self {
            class,
            message: message.into(),
            status: None,
            retry_after_seconds: None,
        }
    }

    pub fn connector(message: impl Into<String>) -> Self {
        Self::new("ConnectorError", message)
    }

    pub fn http(status: u16) -> Self {
        Self {
            class: "HTTPError",
            message: format!("HTTP status {status}"),
            status: Some(status),
            retry_after_seconds: None,
        }
    }

    pub fn missing() -> Self {
        Self::new("FileNotFoundError", "recorded fixture not found")
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }
}

impl From<std::io::Error> for SourceError {
    fn from(error: std::io::Error) -> Self {
        let class = if error.kind() == std::io::ErrorKind::NotFound {
            "FileNotFoundError"
        } else {
            "OSError"
        };
        Self::new(class, "source file operation failed")
    }
}

impl From<serde_json::Error> for SourceError {
    fn from(_: serde_json::Error) -> Self {
        Self::value("invalid JSON")
    }
}

impl From<careerbrew_vault::atomic::StoreError> for SourceError {
    fn from(_: careerbrew_vault::atomic::StoreError) -> Self {
        Self::new("StoreError", "source state write failed")
    }
}

impl From<careerbrew_vault::secrets::SecretError> for SourceError {
    fn from(error: careerbrew_vault::secrets::SecretError) -> Self {
        Self::new("SecretError", error.message)
    }
}

impl From<careerbrew_vault::transfer::TransferError> for SourceError {
    fn from(error: careerbrew_vault::transfer::TransferError) -> Self {
        Self::new(error.class, error.message)
    }
}

impl From<careerbrew_setup::SetupError> for SourceError {
    fn from(error: careerbrew_setup::SetupError) -> Self {
        Self::new(error.class, error.message)
    }
}

pub type Result<T> = std::result::Result<T, SourceError>;

pub fn context() -> Result<careerbrew_vault::transfer::Context> {
    Ok(careerbrew_vault::transfer::Context::from_env()?)
}

pub fn resolve(reference: &str) -> Result<String> {
    match careerbrew_vault::secrets::backend_of(reference)? {
        "env" => std::env::var(reference.strip_prefix("env:").unwrap_or_default())
            .map_err(|_| SourceError::new("SecretError", "environment secret is not set")),
        _ => Err(SourceError::new(
            "SecretError",
            "the synthetic component accepts env secret references only",
        )),
    }
}

pub fn secret_backend(reference: &str) -> Result<&'static str> {
    Ok(careerbrew_vault::secrets::backend_of(reference)?)
}

/// Effective host policy snapshot for one component invocation. `None` is the
/// existing unrestricted policy; a malformed list is never read as unrestricted.
pub fn allowed_hosts() -> Result<Option<Vec<String>>> {
    let policy = careerbrew_setup::plugins::effective_policy()?;
    allowed_hosts_from_policy(&policy)
}

/// Read the host restriction from the same policy snapshot as the caller.
pub fn allowed_hosts_from_policy(policy: &serde_json::Value) -> Result<Option<Vec<String>>> {
    match field(policy, "allowed_hosts") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Array(hosts)) => hosts
            .iter()
            .map(|host| {
                host.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| SourceError::value("allowed_hosts must contain strings"))
            })
            .collect::<Result<Vec<_>>>()
            .map(Some),
        Some(_) => Err(SourceError::value("allowed_hosts must be a list")),
    }
}

pub fn field<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    value::get(value, key)
}

pub fn text(value: Option<&serde_json::Value>) -> String {
    value::text(value)
}

pub fn typed(value: serde_json::Value) -> serde_json::Value {
    value::typed(&value)
}
