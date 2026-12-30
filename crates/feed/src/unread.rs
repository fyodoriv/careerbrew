//! The connector sources that the last pull could not read in full, and since
//! when (#3332). One entry for each source, so one ended sign-in is one
//! message. An entry holds the source, the error class and the repair command:
//! never a token, an address or a text of the source.
//!
//! Lifecycle: `work/feed/source-errors.json` in the owner's data folder. Each
//! pull replaces it; a pull with no fault empties it. It is not created
//! before the first fault.

use crate::{now_utc_iso, read_json, write_json_if_changed, Result};
use chrono::Utc;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "work/feed/source-errors.json";

/// Slack's codes for a sign-in that a new token repairs.
pub(crate) const SLACK_SIGN_IN: [&str; 6] = [
    "invalid_auth",
    "not_authed",
    "token_revoked",
    "token_expired",
    "account_inactive",
    "missing_scope",
];

/// What one pull found wrong with one source.
#[derive(Default)]
pub(crate) struct Fault {
    /// The error class and the repair command of a source that gave nothing.
    pub error: Option<(&'static str, String)>,
    /// What is missing from a source that gave a part.
    pub notes: Vec<String>,
}

/// By origin, then kind.
pub(crate) type Pull = BTreeMap<(String, String), Fault>;

/// The one command that repairs this error.
pub(crate) fn fix(cfg: &Value, class: &str, message: &str) -> String {
    let kind = cfg["kind"].as_str().unwrap_or_default();
    let sign_in = matches!(class, "MissingSecretError" | "ReconnectNeeded")
        || (class == "HTTPError"
            && ["HTTP Error 401", "HTTP Error 403"]
                .iter()
                .any(|status| message.starts_with(status)))
        || SLACK_SIGN_IN
            .iter()
            .any(|code| message.starts_with(&format!("slack error: {code} ")));
    if !sign_in {
        return "careerbrew work feed pull".into();
    }
    // A plugin's source is not in the owner's connector file.
    let plugin = !matches!(cfg["origin"].as_str(), None | Some("" | "user"));
    match cfg["token"]
        .as_str()
        .and_then(|t| t.strip_prefix("keychain:"))
    {
        Some(name) if plugin => format!("careerbrew secret set {name}"),
        _ => format!("careerbrew connect {kind}"),
    }
}

/// Replaces the saved entries with what this pull found. A source that still
/// fails keeps its first time.
pub(crate) fn record(root: &Path, pull: Pull) -> Result<()> {
    if pull.is_empty() && !root.join(FILE).exists() {
        return Ok(());
    }
    // A damaged file holds nothing this pull cannot write again.
    let old = read_json(root, FILE, json!({})).unwrap_or_default();
    let mut next = Map::new();
    for ((origin, kind), fault) in pull {
        let key = format!("{origin}/{kind}");
        let since = old[&key]["since"]
            .as_str()
            .map_or_else(now_utc_iso, str::to_owned);
        let mut entry = json!({"origin": origin, "kind": kind, "since": since});
        if let Some((class, fix)) = fault.error {
            entry["error"] = json!(class);
            entry["fix"] = json!(fix);
        }
        // A note can end with an error text, which can name an address.
        let notes: Vec<String> = fault
            .notes
            .iter()
            .map(|note| match note.split_once(" is not complete: ") {
                Some((list, _)) => format!("{list} is not complete"),
                None => note.clone(),
            })
            .collect();
        if !notes.is_empty() {
            entry["notes"] = json!(notes);
        }
        next.insert(key, entry);
    }
    write_json_if_changed(root, FILE, &Value::Object(next))?;
    Ok(())
}

/// No feed source is left, so no message is left.
pub fn clear(root: &Path) -> Result<()> {
    record(root, Pull::new())
}

/// One saved entry, ready to show.
#[derive(Debug)]
pub struct Unread {
    pub origin: String,
    pub kind: String,
    since: String,
    /// The error class and the repair command.
    error: Option<(String, String)>,
    notes: Vec<String>,
}

impl Unread {
    /// The row name of the source in the health list.
    pub fn name(&self) -> String {
        match self.origin.as_str() {
            "user" => self.kind.clone(),
            origin => format!("{} ({origin})", self.kind),
        }
    }

    /// The command that repairs a source that gave nothing.
    pub fn repair(&self) -> Option<&str> {
        self.error.as_ref().map(|(_, fix)| fix.as_str())
    }

    fn since(&self) -> String {
        careerbrew_vault::clock::aware_at(&self.since).map_or_else(
            || "an unknown time".into(),
            |at| {
                at.with_timezone(&Utc)
                    .format("%Y-%m-%d %H:%M UTC")
                    .to_string()
            },
        )
    }

    /// The sentence of the health list.
    pub fn health_note(&self) -> String {
        match &self.error {
            Some((class, fix)) => format!(
                "could not be read since {} ({class}). Run `{fix}`.",
                self.since()
            ),
            None => format!(
                "read only in part since {}. {}",
                self.since(),
                self.notes.join("; ")
            ),
        }
    }

    /// The step of the source's row in Setup; none for a part that is missing.
    pub fn setup_step(&self) -> Option<String> {
        let (class, fix) = self.error.as_ref()?;
        let name = match self.kind.as_str() {
            "slack" => "Slack",
            "pagerduty" => "PagerDuty",
            "outlook" => "Outlook",
            kind => kind,
        };
        Some(format!(
            "{name} could not be read since {} ({class}). Run: {fix}",
            self.since()
        ))
    }
}

/// The entries of a saved file's content.
pub fn entries(saved: &Value) -> Vec<Unread> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    saved
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, row)| {
            Some(Unread {
                origin: text(&row["origin"])?,
                kind: text(&row["kind"])?,
                since: text(&row["since"])?,
                error: text(&row["error"]).zip(text(&row["fix"])),
                notes: row["notes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(text)
                    .collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keychain_name_goes_into_a_command_only_when_it_is_plain() {
        let repair = |name: &str| {
            let token = format!("keychain:{name}");
            let cfg = json!({"kind": "slack", "origin": "acme", "token": token});
            fix(&cfg, "MissingSecretError", "")
        };
        assert_eq!(
            repair("acme.slack_token-1"),
            "careerbrew secret set acme.slack_token-1"
        );
        for name in ["https://example.com/acme", "a b", "x;y", ""] {
            assert_eq!(repair(name), "careerbrew connect slack", "{name}");
        }
    }
}
