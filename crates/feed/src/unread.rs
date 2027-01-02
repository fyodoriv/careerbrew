//! The connector sources that the last pull could not read in full, and since
//! when (#3332). One entry for each source, so one ended sign-in is one
//! message. An entry holds the source, the error class and the repair command:
//! never a token, an address or a text of the source.
//!
//! Lifecycle: `work/feed/source-errors.json` in the owner's data folder.
//! A full pull replaces it. A partial pull keeps errors for unseen sources.
//! The first fault creates the file.

use crate::{now_utc_iso, read_json, write_json, write_json_if_changed, Result};
use chrono::Utc;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "work/feed/source-errors.json";

/// The note of a pull that cannot write the list.
pub const NOT_SAVED: &str = "unread sources: the list could not be saved. \
    Run `careerbrew work feed pull` again later.";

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

/// By origin, kind, place among the connectors of that origin and kind (from 1
/// in configuration order), and how many of them there are.
pub(crate) type Pull = BTreeMap<(String, String, usize, usize), Fault>;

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
    // Only a plain name goes into a command that a person runs.
    let plain = |name: &&str| {
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    match cfg["token"]
        .as_str()
        .and_then(|t| t.strip_prefix("keychain:"))
        .filter(plain)
    {
        Some(name) if plugin => format!("careerbrew secret set {name}"),
        _ => format!("careerbrew connect {kind}"),
    }
}

/// User sources precede user connectors in the full pull.
#[derive(Clone, Copy)]
pub enum MissingList {
    Sources,
    Connectors,
}

type Counts<'a> = BTreeMap<(String, &'a str), usize>;

/// A full pull replaces all entries. On a partial pull, the last full
/// group size tells us how many places belong to the missing list.
pub(crate) fn record(
    root: &Path,
    pull: Pull,
    partial: Option<(MissingList, &Counts<'_>)>,
) -> Result<()> {
    if pull.is_empty() && !root.join(FILE).exists() {
        return Ok(());
    }
    // A damaged file holds nothing this pull cannot write again.
    let old = read_json(root, FILE, json!({}))
        .ok()
        .filter(Value::is_object);
    let mut next = Map::new();
    let mut positions = BTreeMap::new();
    if let (Some((missing, counts)), Some(Value::Object(previous))) = (partial, &old) {
        for (key, row) in previous {
            let Some(saved) = entry(row) else { continue };
            let seen = counts
                .get(&(saved.origin.clone(), saved.kind.as_str()))
                .copied()
                .unwrap_or(0);
            if saved.origin != "user" || saved.of <= seen {
                continue;
            }
            let offset = match missing {
                MissingList::Sources => saved.of - seen,
                MissingList::Connectors => 0,
            };
            positions.insert(saved.kind, (offset, saved.of));
            if saved.place <= offset || saved.place > offset + seen {
                next.insert(key.clone(), row.clone());
            }
        }
    }
    for ((origin, kind, mut place, mut of), fault) in pull {
        if origin == "user" {
            if let Some(&(offset, total)) = positions.get(&kind) {
                place += offset;
                of = total;
            }
        }
        let key = match place {
            1 => format!("{origin}/{kind}"),
            _ => format!("{origin}/{kind}#{place}"),
        };
        // The first time holds only for the same set of connectors.
        let since = old
            .as_ref()
            .map(|old| &old[&key])
            .filter(|entry| entry["of"].as_u64() == u64::try_from(of).ok())
            .and_then(|entry| entry["since"].as_str())
            .filter(|since| careerbrew_vault::clock::aware_at(since).is_some())
            .map_or_else(now_utc_iso, str::to_owned);
        let mut entry = json!({"origin": origin, "kind": kind, "place": place, "of": of,
            "since": since});
        if let Some((class, fix)) = fault.error {
            entry["error"] = json!(class);
            entry["fix"] = json!(fix);
        }
        if !fault.notes.is_empty() {
            entry["notes"] = json!(fault.notes);
        }
        next.insert(key, entry);
    }
    let next = Value::Object(next);
    // The comparison reads the old file first, which fails on one that is not
    // text: a damaged file is written without it.
    if old.is_some() {
        write_json_if_changed(root, FILE, &next)?;
    } else {
        write_json(root, FILE, &next)?;
    }
    Ok(())
}

/// No feed source is left, so no message is left.
pub fn clear(root: &Path) -> Result<()> {
    record(root, Pull::new(), None)
}

/// One saved entry, ready to show.
#[derive(Debug, Default)]
pub struct Unread {
    pub origin: String,
    pub kind: String,
    /// The place among the connectors of this origin and kind, from 1.
    pub place: usize,
    /// How many connectors of this origin and kind the pull had.
    pub of: usize,
    /// The saved list itself could not be read; no source is known.
    damaged: bool,
    since: String,
    /// The error class and the repair command.
    error: Option<(String, String)>,
    notes: Vec<String>,
}

impl Unread {
    /// The row name in the health list. It is not the name of a direct
    /// source, so no other row changes.
    pub fn name(&self) -> String {
        if self.damaged {
            return "connector sources".into();
        }
        let mut name = format!("{} connector", self.kind);
        if self.place > 1 {
            name.push_str(&format!(" {}", self.place));
        }
        if self.origin != "user" {
            name.push_str(&format!(" ({})", self.origin));
        }
        name
    }

    /// The command that repairs a source that gave nothing.
    pub fn repair(&self) -> Option<&str> {
        self.error.as_ref().map(|(_, fix)| fix.as_str())
    }

    /// A partial Slack result can carry the same sign-in instruction
    /// inside a thread note even though the search itself succeeded.
    pub fn connect_command(&self) -> Option<&str> {
        if let Some(fix) = self.repair() {
            return fix.starts_with("careerbrew connect ").then_some(fix);
        }
        (self.kind == "slack"
            && self
                .notes
                .iter()
                .any(|note| note.contains("Run `careerbrew connect slack`.")))
        .then_some("careerbrew connect slack")
    }

    /// Only the owner's device sign-in can supersede this saved repair.
    pub fn outlook_sign_in(&self) -> bool {
        self.origin == "user"
            && self.kind == "outlook"
            && self.error.as_ref().is_some_and(|(class, fix)| {
                class == "ReconnectNeeded" && fix == "careerbrew connect outlook"
            })
    }

    /// The saved failure remains dated. Only the response copy changes
    /// when a sign-in succeeded or the failed account may have gone away.
    pub fn request_fresh_pull(&mut self) {
        if let Some((_, fix)) = &mut self.error {
            "careerbrew work feed pull".clone_into(fix);
        } else if self.kind == "slack" {
            for note in &mut self.notes {
                *note = note.replace(
                    "Run `careerbrew connect slack`.",
                    "Run `careerbrew work feed pull`.",
                );
            }
        }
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
        if self.damaged {
            return "the list of unread sources could not be read. \
                Run `careerbrew work feed pull`."
                .into();
        }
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

    /// The step of the source's row in Setup.
    pub fn setup_step(&self) -> Option<String> {
        if self.damaged {
            return None;
        }
        let name = match self.kind.as_str() {
            "slack" => "Slack",
            "pagerduty" => "PagerDuty",
            "outlook" => "Outlook",
            kind => kind,
        };
        Some(match &self.error {
            Some((class, fix)) => format!(
                "{name} could not be read since {} ({class}). Run: {fix}",
                self.since()
            ),
            None => format!("{name} was {}", self.health_note()),
        })
    }
}

/// One entry; `None` for one that is not complete and valid.
fn entry(row: &Value) -> Option<Unread> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let number = |value: &Value| usize::try_from(value.as_u64()?).ok();
    let error = match (row.get("error"), row.get("fix")) {
        (None, None) => None,
        (Some(error), Some(fix)) => Some((text(error)?, text(fix)?)),
        _ => return None,
    };
    let notes = match row.get("notes") {
        None => Vec::new(),
        Some(notes) => notes.as_array()?.iter().map(text).collect::<Option<_>>()?,
    };
    let (place, of) = (number(&row["place"])?, number(&row["of"])?);
    let since = text(&row["since"])?;
    careerbrew_vault::clock::aware_at(&since)?;
    if place == 0 || place > of || (error.is_none() && notes.is_empty()) {
        return None;
    }
    Some(Unread {
        origin: text(&row["origin"])?,
        kind: text(&row["kind"])?,
        place,
        of,
        damaged: false,
        since,
        error,
        notes,
    })
}

/// The entries of a saved file's content; `None` stands for a file that could
/// not be read. A damaged list, or a damaged entry in it, is one unknown
/// entry beside the good ones: it never hides another answer.
pub fn entries(saved: Option<&Value>) -> Vec<Unread> {
    let damaged = || Unread {
        damaged: true,
        ..Unread::default()
    };
    let rows = match saved {
        Some(Value::Object(rows)) => rows,
        _ => return vec![damaged()],
    };
    let mut out: Vec<Unread> = rows.values().filter_map(entry).collect();
    if out.len() < rows.len() {
        out.insert(0, damaged());
    }
    out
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
