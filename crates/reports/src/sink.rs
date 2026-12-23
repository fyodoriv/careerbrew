//! The company telemetry sink (issue #282): a company plugin sends the same
//! allowlisted event objects to its own log system — a Splunk HEC collector or
//! a local file — instead of PostHog. The base repository never holds a company
//! host, an index name or a token; the manifest block carries a secret reference
//! and the token is resolved at send time, never stored, logged or printed.
//!
//! The decision is the merged `policy.telemetry_sink` (strictest wins; two
//! different non-off sinks merge to a conflict that refuses every send and
//! says so). The default, with no plugin sink, is `Sink::Posthog` and the
//! Python transport keeps the events.

use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Rotate at five megabytes: the old file becomes `<path>.1`.
const ROTATE_BYTES: u64 = 5 * 1024 * 1024;
/// The default HEC sourcetype when the plugin names none.
pub const DEFAULT_SOURCETYPE: &str = "careerbrew:event";

/// Why one sink delivery failed. The message never holds the token.
#[derive(Debug)]
pub struct SinkError {
    pub class: &'static str,
    pub message: String,
}

impl SinkError {
    fn io(error: std::io::Error) -> Self {
        Self {
            class: "OSError",
            message: format!("the telemetry sink could not write ({error})"),
        }
    }
    fn refused(message: impl Into<String>) -> Self {
        Self {
            class: "refused",
            message: message.into(),
        }
    }
}

/// A Splunk HEC collector destination. `token` is a secret reference.
#[derive(Clone, Debug, PartialEq)]
pub struct Hec {
    pub url: String,
    pub token: String,
    pub index: Option<String>,
    pub sourcetype: Option<String>,
    /// `ask` keeps the user's one-time question; `managed` decided by the company.
    pub consent: String,
    /// The plugin that set the sink.
    pub plugin: String,
}

/// A local file destination: one JSON line per event, rotated at 5 MB.
#[derive(Clone, Debug, PartialEq)]
pub struct FileSink {
    pub path: PathBuf,
    pub consent: String,
    pub plugin: String,
}

/// The merged `policy.telemetry_sink` as a decision.
#[derive(Clone, Debug, PartialEq)]
pub enum Sink {
    /// No plugin sink: PostHog keeps the events.
    Posthog,
    /// A plugin (or its `telemetry: false`) turned every send off.
    Off {
        plugin: String,
    },
    /// Two plugins set different non-off sinks: refuse every send and say so.
    Conflict {
        plugins: Vec<String>,
        why: String,
    },
    Hec(Hec),
    File(FileSink),
}

impl Sink {
    /// The decision for a merged plugin policy (`plugins.merge_policy`).
    pub fn from_policy(policy: &Value) -> Sink {
        let Some(sink) = policy.get("telemetry_sink") else {
            return Sink::Posthog;
        };
        let kind = sink.get("kind").and_then(Value::as_str).unwrap_or("");
        let text = |key: &str| sink.get(key).and_then(Value::as_str).map(str::to_owned);
        match kind {
            "off" => Sink::Off {
                plugin: text("plugin").unwrap_or_default(),
            },
            "conflict" => Sink::Conflict {
                plugins: sink
                    .get("plugins")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                why: text("why").unwrap_or_default(),
            },
            "splunk-hec" => Sink::Hec(Hec {
                url: text("url").unwrap_or_default(),
                token: text("token").unwrap_or_default(),
                index: text("index"),
                sourcetype: text("sourcetype"),
                consent: text("consent").unwrap_or_else(|| "ask".into()),
                plugin: text("plugin").unwrap_or_default(),
            }),
            "file" => Sink::File(FileSink {
                path: PathBuf::from(text("path").unwrap_or_default()),
                consent: text("consent").unwrap_or_else(|| "ask".into()),
                plugin: text("plugin").unwrap_or_default(),
            }),
            "posthog" => Sink::Posthog,
            // A block Python installed without native validation (the native
            // program was present but declined the install): never fall back
            // to PostHog — refuse every send and name the fix.
            _ if policy.get("telemetry_sink").is_some() => Sink::Conflict {
                plugins: Vec::new(),
                why: "the telemetry sink kind is not readable; every send is refused (fix: careerbrew plugin verify)".into(),
            },
            _ => Sink::Posthog,
        }
    }

    /// The manifest `kind`, for `careerbrew telemetry status`.
    pub fn kind(&self) -> &'static str {
        match self {
            Sink::Posthog => "posthog",
            Sink::Off { .. } => "off",
            Sink::Conflict { .. } => "conflict",
            Sink::Hec(_) => "splunk-hec",
            Sink::File(_) => "file",
        }
    }

    /// Where the events go, for status lines and the consent question.
    pub fn destination(&self) -> String {
        match self {
            Sink::Hec(hec) => hec
                .url
                .split_once("://")
                .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
                .unwrap_or(&hec.url)
                .rsplit('@')
                .next()
                .unwrap_or("")
                .to_owned(),
            Sink::File(file) => file.path.to_string_lossy().into_owned(),
            _ => String::new(),
        }
    }

    /// `consent: managed` means the company decided: no question, sends on.
    pub fn managed(&self) -> bool {
        match self {
            Sink::Hec(hec) => hec.consent == "managed",
            Sink::File(file) => file.consent == "managed",
            _ => false,
        }
    }

    /// The plugin that set the sink ("" for the default service).
    pub fn plugin(&self) -> String {
        match self {
            Sink::Off { plugin } => plugin.clone(),
            Sink::Hec(hec) => hec.plugin.clone(),
            Sink::File(file) => file.plugin.clone(),
            _ => String::new(),
        }
    }
}

/// `error_logs` is false by default: with it, a failed web control (`web.act`
/// with `status: error`) may also carry the exception class. The strip runs on
/// every sink, so no sink sees the class when the flag is off.
fn error_logs_on(policy: &Value) -> bool {
    policy
        .get("telemetry_sink")
        .and_then(|sink| sink.get("error_logs"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The one object any sink receives for an event (issue #282: the same
/// allowlisted objects go to every sink; a plugin sink gets no extra field):
/// the PostHog properties without the two PostHog-only flags, plus the
/// install id.
fn event_object(event: &Value, install_id: &str, keep_error: bool) -> Map<String, Value> {
    let mut object = event
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    object.remove("$process_person_profile");
    object.remove("$geoip_disable");
    if !keep_error
        && event.get("event").and_then(Value::as_str) == Some("web.act")
        && object.get("status").and_then(Value::as_str) == Some("error")
    {
        object.remove("error");
    }
    object.insert("install_id".into(), json!(install_id));
    object
}

/// One event's epoch seconds from its `YYYY-MM-DDTHH:MM:SSZ` stamp.
fn epoch_seconds(event: &Value) -> i64 {
    let stamp = event.get("timestamp").and_then(Value::as_str).unwrap_or("");
    chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%SZ")
        .map(|parsed| parsed.and_utc().timestamp())
        .unwrap_or(0)
}

/// The exact Splunk HEC body: one JSON object per event — `time` in epoch
/// seconds, `host` and `source` `careerbrew`, `sourcetype` (or
/// `careerbrew:event`), `index` only when the plugin set one, and `event` the
/// allowlisted object — the objects joined by newlines.
pub fn hec_body(events: &[Value], install_id: &str, sink: &Hec, keep_error: bool) -> String {
    let sourcetype = sink.sourcetype.as_deref().unwrap_or(DEFAULT_SOURCETYPE);
    events
        .iter()
        .map(|event| {
            let mut record = Map::new();
            record.insert("time".into(), json!(epoch_seconds(event)));
            record.insert("host".into(), json!("careerbrew"));
            record.insert("source".into(), json!("careerbrew"));
            record.insert("sourcetype".into(), json!(sourcetype));
            if let Some(index) = &sink.index {
                record.insert("index".into(), json!(index));
            }
            record.insert(
                "event".into(),
                Value::Object(event_object(event, install_id, keep_error)),
            );
            Value::Object(record).to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The newline-delimited file body: the same event objects, one JSON per line.
pub fn file_body(events: &[Value], install_id: &str, keep_error: bool) -> String {
    let lines = events
        .iter()
        .map(|event| Value::Object(event_object(event, install_id, keep_error)).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    if lines.is_empty() {
        lines
    } else {
        format!("{lines}\n")
    }
}

/// True when the deepest existing prefix of `path` (the file itself, a parent
/// folder, or the place the file will appear under) is a symlink. Symlinks in
/// the platform plumbing above the deepest existing folder (macOS maps `/var`
/// to `/private/var`) are not user-controlled and do not refuse the write.
fn symlink_in_existing_chain(path: &Path) -> bool {
    let mut deepest = PathBuf::new();
    let mut prefix = PathBuf::new();
    for part in path.components() {
        prefix.push(part.as_os_str());
        if std::fs::symlink_metadata(&prefix).is_ok() {
            deepest = prefix.clone();
        } else {
            break;
        }
    }
    !deepest.as_os_str().is_empty()
        && std::fs::symlink_metadata(&deepest)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
}

/// Append one line per event to the file sink (issue #282): the file is
/// created with mode 600, rotated to `<path>.1` past five megabytes, and the
/// write refuses a symlinked file or parent folder (`O_NOFOLLOW`), a
/// cloud-synced folder, and a symlinked rotation target. `cloud` names the
/// cloud service for a path ("" when none uploads it).
pub fn append_file(
    path: &Path,
    body: &[u8],
    cloud: &dyn Fn(&Path) -> String,
) -> Result<(), SinkError> {
    append_file_with_rotate(path, body, cloud, ROTATE_BYTES)
}

fn append_file_with_rotate(
    path: &Path,
    body: &[u8],
    cloud: &dyn Fn(&Path) -> String,
    rotate_bytes: u64,
) -> Result<(), SinkError> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let expanded = careerbrew_setup::expand_user(path, &home);
    if symlink_in_existing_chain(&expanded) {
        return Err(SinkError::refused(
            "the telemetry file sink refuses a symlinked file or folder",
        ));
    }
    if !cloud(&careerbrew_setup::resolved(&expanded)).is_empty() {
        return Err(SinkError::refused(
            "the telemetry file sink refuses a cloud-synced folder",
        ));
    }
    let oversized = std::fs::metadata(&expanded)
        .map(|meta| meta.len() + body.len() as u64 > rotate_bytes)
        .unwrap_or(false);
    if oversized {
        let rotated = PathBuf::from(format!("{}.1", expanded.display()));
        if std::fs::symlink_metadata(&rotated)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(SinkError::refused(
                "the telemetry file sink refuses a symlinked rotation target",
            ));
        }
        std::fs::rename(&expanded, &rotated).map_err(SinkError::io)?;
    }
    let mut open = std::fs::OpenOptions::new();
    open.create(true).append(true).mode(0o600);
    open.custom_flags(libc::O_NOFOLLOW);
    let mut file = open.open(&expanded).map_err(SinkError::io)?;
    // A create must not widen a mode an admin tightened.
    let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    file.write_all(body).map_err(SinkError::io)?;
    Ok(())
}

/// Deliver the allowlisted events to the active sink (issue #282). PostHog is
/// the Python transport's job; `deliver` serves the plugin sinks and refuses
/// the rest. A failure keeps the events queued: the caller never advances the
/// cursor on an error here, and the message never holds the token.
pub fn deliver(
    events: &[Value],
    policy: &Value,
    install_id: &str,
    timeout: std::time::Duration,
) -> Result<usize, SinkError> {
    match Sink::from_policy(policy) {
        Sink::Posthog => Err(SinkError::refused("no plugin telemetry sink is set")),
        Sink::Off { plugin } => Err(SinkError::refused(format!(
            "telemetry is off (plugin {plugin} turned every send off)"
        ))),
        Sink::Conflict { why, .. } => Err(SinkError::refused(why)),
        Sink::Hec(hec) => {
            if events.is_empty() {
                return Ok(0);
            }
            let body = hec_body(events, install_id, &hec, error_logs_on(policy));
            let token = careerbrew_sources::transport::secret(&hec.token).map_err(|error| SinkError {
                class: error.class,
                message: "the telemetry sink token did not resolve (fix: check the plugin's secret reference)"
                    .into(),
            })?;
            let allowed = careerbrew_sources::allowed_hosts().unwrap_or(None);
            careerbrew_sources::transport::Transport::from_env()
                .within(timeout)
                .post_text(
                    &hec.url,
                    &[("Authorization", format!("Splunk {token}"))],
                    &body,
                    allowed.as_deref(),
                )
                .map_err(|error| SinkError {
                    class: error.class,
                    message: format!(
                        "the telemetry sink did not accept the events ({})",
                        error.message
                    ),
                })?;
            Ok(events.len())
        }
        Sink::File(file) => {
            if events.is_empty() {
                return Ok(0);
            }
            let body = file_body(events, install_id, error_logs_on(policy));
            let cloud = |path: &Path| {
                careerbrew_vault::transfer::Context::from_env()
                    .map(|ctx| ctx.cloud_synced(path))
                    .unwrap_or_default()
            };
            append_file(&file.path, body.as_bytes(), &cloud)?;
            Ok(events.len())
        }
    }
}

#[cfg(test)]
mod tests;
