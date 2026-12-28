//! Review status as emoji reactions on the chat message that asked for it.
//! Off until `review_status_reactions` is set. This module plans the reactions
//! and keeps the state in `work/live/reactions.json`; a [`ChatClient`] does them.

use crate::{emit, read_json, review, setting_text, text, write_json, Result};
use careerbrew_sources::transport::{self, Transport};
use careerbrew_vault::canon::Canon;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;

const SETTING: &str = "review_status_reactions";
const STATE: &str = "work/live/reactions.json";
const SLACK: &str = "https://slack.com/api";
/// A posted result is looked up again this long after the ask, so a later
/// review replaces it.
const RECENT_DAYS: i64 = 7;
/// An ask is dropped this long after it, with the reaction it has then.
const KEEP_DAYS: i64 = 30;
/// The chat's answer for a message that was deleted.
const GONE: &str = "message_not_found";

/// The connector of the chat tool. It acts as the owner.
pub trait ChatClient {
    /// `false`: the owner's reaction of this name was on the message already.
    fn add(&self, channel: &str, ts: &str, name: &str) -> std::result::Result<bool, String>;
    fn remove(&self, channel: &str, ts: &str, name: &str) -> std::result::Result<(), String>;
}

/// The owner's review of a pull request link, submitted after `since`.
pub type Verdict<'a> = dyn Fn(&str, &str) -> review::MyReview + 'a;

/// The reaction name of each status, or `None` when the setting is off.
fn names(root: &Path) -> Result<Option<[(&'static str, String); 4]>> {
    let value = setting_text(root, SETTING, "")?;
    let value = value.trim();
    if matches!(value, "" | "off" | "false" | "None") {
        return Ok(None);
    }
    let mut names = [
        ("seen", "eyes".to_owned()),
        ("approved", "white_check_mark".to_owned()),
        ("commented", "speech_balloon".to_owned()),
        ("changes", "x".to_owned()),
    ];
    for part in value.split(',') {
        if let Some((status, name)) = part.split_once('=') {
            let name = name.trim().trim_matches(':');
            for row in &mut names {
                if row.0 == status.trim() && !name.is_empty() {
                    row.1 = name.to_owned();
                }
            }
        }
    }
    Ok(Some(names))
}

/// Channel, message time and thread time of a chat permalink.
fn message(url: &str) -> Option<(String, String, String)> {
    let (_, tail) = url.split_once("/archives/")?;
    let (channel, tail) = tail.split_once("/p")?;
    let (digits, query) = tail.split_once('?').unwrap_or((tail, ""));
    if digits.len() < 7 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (seconds, micros) = digits.split_at(digits.len() - 6);
    let ts = format!("{seconds}.{micros}");
    let thread = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("thread_ts="))
        .unwrap_or(&ts)
        .to_owned();
    Some((channel.to_owned(), ts, thread))
}

fn number(ts: &str) -> f64 {
    ts.parse().unwrap_or_default()
}

fn list(entry: &Value, key: &str) -> Vec<Value> {
    entry[key].as_array().cloned().unwrap_or_default()
}

/// Keeps one review ask. A newer ask by the same person in the same thread
/// takes its place, and the earlier reactions of careerbrew are to be removed.
pub fn record_ask(root: &Path, row: &Value, pr_url: &str) -> Result<()> {
    if names(root)?.is_none() {
        return Ok(());
    }
    let Some((channel, ts, thread)) = message(&text(row.get("url"))) else {
        return Ok(());
    };
    let mut asker = text(row.get("actor_id"));
    if asker.is_empty() {
        asker = text(row.get("actor"));
    }
    let key = format!("{channel}:{thread}:{asker}");
    let mut state = read_json(root, STATE, json!({}))?;
    let mut remove = list(&state[&key], "remove");
    if let Some(old) = state.get(&key) {
        let old_ts = text(old.get("ts"));
        if number(&ts) <= number(&old_ts) {
            return Ok(());
        }
        for name in list(old, "added") {
            remove.push(json!({"ts": old_ts, "name": name}));
        }
    }
    state[&key] = json!({
        "channel": channel, "ts": ts, "url": pr_url, "asked": text(row.get("at")),
        "added": [], "theirs": [], "remove": remove, "result": "",
    });
    write_json(root, STATE, &state)
}

/// The time since the ask; `None` when it cannot be read.
fn age(asked: &str) -> Option<chrono::Duration> {
    use careerbrew_vault::clock;
    let now = clock::aware().unwrap_or_else(|| chrono::Utc::now().fixed_offset());
    clock::aware_at(asked).map(|at| now - at)
}

/// Brings the chat up to the kept state. A call that fails stays planned and is
/// tried again on the next cycle. An ask is dropped after its pull request is
/// closed or its message is deleted, once the reactions of earlier asks are
/// removed, and in any case when it is `KEEP_DAYS` old. The reaction on the
/// message then stays. Returns what was done.
pub fn sync(root: &Path, client: &dyn ChatClient, verdict: &Verdict<'_>) -> Result<Vec<String>> {
    let Some(names) = names(root)? else {
        return Ok(Vec::new());
    };
    let name_of = |status: &str| {
        names
            .iter()
            .find(|row| row.0 == status)
            .map(|row| row.1.clone())
    };
    let mut state = read_json(root, STATE, json!({}))?;
    let mut done = Vec::new();
    let mut failed = None;
    let entries: Map<String, Value> = state.as_object().cloned().unwrap_or_default();
    for (key, mut entry) in entries {
        let before = entry.clone();
        let channel = text(entry.get("channel"));
        let ts = text(entry.get("ts"));
        let url = text(entry.get("url"));
        let asked = text(entry.get("asked"));
        let age = age(&asked);
        if age.is_none_or(|age| age >= chrono::Duration::days(KEEP_DAYS)) {
            forget(root, &mut state, &key)?;
            continue;
        }
        let look = text(entry.get("result")).is_empty()
            || age.is_some_and(|age| age <= chrono::Duration::days(RECENT_DAYS));
        // A closed pull request and a deleted message are not asked about again.
        let ended = entry["closed"] == true || entry["gone"] == true;
        if !ended && !url.is_empty() && look {
            let found = verdict(&url, &asked);
            if let Some(result) = found.result {
                entry["result"] = json!(result);
            }
            if found.closed {
                entry["closed"] = json!(true);
            }
        }
        let closed = entry["closed"] == true;
        let mut gone = entry["gone"] == true;
        let result = text(entry.get("result"));
        let status = if result.is_empty() { "seen" } else { &result };
        // Without a reaction to show, only the planned removals are left.
        let wanted = if gone || (closed && result.is_empty()) {
            None
        } else {
            let Some(wanted) = name_of(status) else {
                continue;
            };
            Some(wanted)
        };
        let mut retry = false;
        let mut added = list(&entry, "added");
        let mut remove = list(&entry, "remove");
        if let Some(wanted) = &wanted {
            for name in &added {
                if name.as_str() != Some(wanted) {
                    remove.push(json!({"ts": ts, "name": name}));
                }
            }
            added.retain(|name| name.as_str() == Some(wanted));
        }
        let mut restoring = false;
        remove.retain(|old| {
            let (at, name) = (text(old.get("ts")), text(old.get("name")));
            if at == ts && wanted.as_deref() == Some(name.as_str()) {
                // A failed removal may have reached chat. Confirm with add.
                restoring = true;
                return false;
            }
            match client.remove(&channel, &at, &name) {
                Ok(()) => {
                    done.push(format!("removed {name}"));
                    false
                }
                Err(error) if error == GONE => false,
                Err(error) => {
                    failed = Some(error);
                    retry = true;
                    true
                }
            }
        });
        let mut theirs = list(&entry, "theirs");
        if let Some(wanted) = wanted {
            let wanted_value = json!(wanted);
            if restoring {
                theirs.retain(|name| name != &wanted_value);
            }
            if !added.contains(&wanted_value) && !theirs.contains(&wanted_value) {
                match client.add(&channel, &ts, &wanted) {
                    Ok(true) => {
                        done.push(format!("added {wanted}"));
                        added.push(wanted_value);
                    }
                    // Only a pending removal proves this existing reaction was ours.
                    Ok(false) if restoring => added.push(wanted_value),
                    Ok(false) => theirs.push(wanted_value),
                    Err(error) if error == GONE => gone = true,
                    Err(error) => {
                        if restoring {
                            remove.push(json!({"ts": ts, "name": wanted}));
                        }
                        failed = Some(error);
                        retry = true;
                    }
                }
            }
        }
        // Nothing is left to do for this ask.
        if (gone || closed) && !retry {
            forget(root, &mut state, &key)?;
            continue;
        }
        if gone {
            entry["gone"] = json!(true);
        }
        entry["added"] = json!(added);
        entry["theirs"] = json!(theirs);
        entry["remove"] = json!(remove);
        if entry != before {
            state[&key] = entry;
            // Saved after each ask, so a stop cannot lose what was added.
            write_json(root, STATE, &state)?;
        }
    }
    if let Some(error) = failed {
        emit(
            root,
            "work.live.error",
            vec![
                ("source_kind", Canon::Str("reactions".into())),
                ("error", Canon::Str(error)),
                ("story", Canon::Str("us-101".into())),
            ],
        )?;
    }
    Ok(done)
}

/// Removes one ask from the kept state. No chat call is made.
fn forget(root: &Path, state: &mut Value, key: &str) -> Result<()> {
    if let Some(asks) = state.as_object_mut() {
        asks.remove(key);
    }
    write_json(root, STATE, state)
}

struct Slack {
    transport: Transport,
    allowed: Option<Vec<String>>,
    auth: Vec<(&'static str, String)>,
}

/// The chat connector. `None` without one, or when the plugin policy's
/// `allowed_connectors` leaves it out or cannot be read.
pub fn slack(root: &Path) -> Option<impl ChatClient> {
    Slack::open(root)
}

impl Slack {
    fn open(root: &Path) -> Option<Self> {
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        if policy["allowed_connectors"]
            .as_array()
            .is_some_and(|kinds| !kinds.iter().any(|kind| kind == "slack"))
        {
            return None;
        }
        let connector = careerbrew_feed::sources::inventory(root)
            .ok()?
            .into_iter()
            .find(|row| text(row.get("kind")) == "slack")?;
        let token = transport::secret(&text(connector.get("token"))).ok()?;
        Some(Self {
            transport: Transport::from_env().within(Duration::from_secs(20)),
            allowed: careerbrew_sources::allowed_hosts().ok()?,
            auth: vec![("Authorization", format!("Bearer {token}"))],
        })
    }

    /// `Ok(false)` when Slack refused with `expected`.
    fn call(
        &self,
        method: &str,
        body: &Value,
        expected: &str,
    ) -> std::result::Result<bool, String> {
        let reply = self
            .transport
            .post_json(
                &format!("{SLACK}/{method}"),
                &self.auth,
                body,
                self.allowed.as_deref(),
            )
            .map_err(|_| "unreachable".to_owned())?;
        if reply["ok"] == json!(true) {
            return Ok(true);
        }
        let code = text(reply.get("error"));
        if code == expected {
            return Ok(false);
        }
        let plain = !code.is_empty()
            && code.len() <= 40
            && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
        Err(if plain { code } else { "unknown".into() })
    }
}

impl ChatClient for Slack {
    fn add(&self, channel: &str, ts: &str, name: &str) -> std::result::Result<bool, String> {
        let body = json!({"channel": channel, "timestamp": ts, "name": name});
        self.call("reactions.add", &body, "already_reacted")
    }

    fn remove(&self, channel: &str, ts: &str, name: &str) -> std::result::Result<(), String> {
        let body = json!({"channel": channel, "timestamp": ts, "name": name});
        self.call("reactions.remove", &body, "no_reaction")
            .map(|_| ())
    }
}

/// The live cycle's step. Without the setting, an ask or a chat connector it
/// does nothing.
pub fn cycle(root: &Path) -> Result<()> {
    if names(root)?.is_none() {
        return Ok(());
    }
    let state = read_json(root, STATE, json!({}))?;
    if state.as_object().is_none_or(Map::is_empty) {
        return Ok(());
    }
    let Some(slack) = Slack::open(root) else {
        return Ok(());
    };
    sync(root, &slack, &|url, since| {
        careerbrew_vault::clock::aware_at(since)
            .and_then(|at| review::my_review(root, url, at).ok())
            .unwrap_or_default()
    })?;
    Ok(())
}
