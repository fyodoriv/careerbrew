//! Build and deliver allowlisted telemetry events for a company sink: a Splunk
//! HEC collector, or a local file.

pub mod file;

use serde_json::{json, Map, Value};
/// The default HEC sourcetype when the plugin names none.
pub const DEFAULT_SOURCETYPE: &str = "careerbrew:event";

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

/// A local file destination. `path` is absolute, or starts with `~/`.
#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    pub path: String,
    /// `ask` or `managed`, as for a collector.
    pub consent: String,
    /// The plugin that set the sink.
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
    File(Local),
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
            "file" => Sink::File(Local {
                path: text("path").unwrap_or_default(),
                consent: text("consent").unwrap_or_else(|| "ask".into()),
                plugin: text("plugin").unwrap_or_default(),
            }),
            "posthog" => Sink::Posthog,
            // A block Python installed without native validation (the native
            // program was present but declined the install): never fall back
            // to PostHog — refuse every send and name the fix.
            _ => Sink::Conflict {
                plugins: Vec::new(),
                why: "the telemetry sink kind is not readable; every send is refused (fix: careerbrew plugin verify)".into(),
            },
        }
    }
}

impl Hec {
    /// The collector authority, without its URL path or query.
    pub fn destination(&self) -> &str {
        self.url
            .split_once("://")
            .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
            .unwrap_or("")
    }
}

/// `error_logs` is false by default: with it, a failed web control (`web.act`
/// with `status: error`) may also carry the exception class. The strip runs on
/// every sink, so no sink sees the class when the flag is off.
pub fn error_logs_on(policy: &Value) -> bool {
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
    object.insert("event".into(), event["event"].clone());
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

/// Resolve the sink's token reference. A secret tool can take a while, so the
/// caller runs its consent and policy checks again before `deliver`.
pub fn token(hec: &Hec) -> Result<String, String> {
    careerbrew_sources::transport::secret(&hec.token)
        .map_err(|_| "the telemetry sink token did not resolve".to_owned())
}

/// Send one HEC batch. A batch is accepted only when HEC returns code 0.
pub fn deliver(
    hec: &Hec,
    token: &str,
    body: &str,
    allowed: Option<&[String]>,
) -> Result<(), String> {
    let answer = careerbrew_sources::transport::Transport::from_env()
        .within(std::time::Duration::from_secs(10))
        .post_text(
            &hec.url,
            &[("Authorization", format!("Splunk {token}"))],
            body,
            allowed,
        )
        .map_err(|error| {
            error.status.map_or_else(
                || "the telemetry sink request failed".into(),
                |code| format!("HTTP status {code}"),
            )
        })?;
    match serde_json::from_slice::<Value>(&answer)
        .ok()
        .and_then(|value| value["code"].as_i64())
    {
        Some(0) => Ok(()),
        Some(code) => Err(format!("HEC status {code}")),
        None => Err("invalid HEC response".into()),
    }
}

#[cfg(test)]
mod tests;
