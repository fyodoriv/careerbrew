//! Read priced calls from the same local archive and cohort for both periods.

use chrono::{NaiveDate, Utc};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub type Reading<T> = Result<T, &'static str>;
pub const BAD: &str = "unreadable chat answer. Check AgentsView and retry";
pub const MISSING: &str = "chat program missing. Install AgentsView and retry";
pub const TIMEOUT: &str = "chat time limit reached. Check the local archive and retry";
pub const NO_COST: &str = "no priced calls. Check the archive dates and retry";
pub const NO_DELIVERY: &str = "no complete delivery list. Refresh the S29 receipt and retry";
pub const NO_BASELINE: &str = "no saved chat group. Run --save-baseline with the frozen inputs";
const EMPTY: &str = "no shared chats with priced calls. Check both periods and retry";
const UNPRICED: &str = "unpriced chat. Refresh local pricing and retry";
const INCOMPLETE: &str = "incomplete chat usage. Refresh the local archive and retry";

const CONTEXT_LIMIT: u64 = 150_000;
const SESSION_LIMIT: usize = 4_000;

fn sessions(
    since: NaiveDate,
    through: NaiveDate,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<BTreeMap<String, u64>> {
    let first = since.to_string();
    let last = through.to_string();

    let flags = [
        "session",
        "list",
        "--local",
        "--json",
        "--date-from",
        &first,
        "--date-to",
        &last,
        "--include-automated",
        "--include-one-shot",
        "--min-messages",
        "0",
        "--limit",
        "500",
    ];
    let mut ids = BTreeMap::new();
    let mut cursors = BTreeSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args = flags.to_vec();
        if let Some(cursor) = cursor.as_deref() {
            args.extend(["--cursor", cursor]);
        }
        let page = read(&args)?;
        for row in page["sessions"].as_array().ok_or(BAD)? {
            let id = row["id"]
                .as_str()
                .filter(|id| !id.is_empty() && !id.starts_with('-'))
                .ok_or(BAD)?;
            if ids
                .insert(id.to_owned(), row["message_count"].as_u64().ok_or(BAD)?)
                .is_some()
            {
                return Err(BAD);
            }
        }
        if ids.len() > SESSION_LIMIT {
            return Err(BAD);
        }
        match page.get("next_cursor") {
            None | Some(Value::Null) => break,
            Some(value) => {
                let next = value.as_str().ok_or(BAD)?;
                if next.is_empty() {
                    break;
                }
                if !cursors.insert(next.to_owned()) {
                    return Err(BAD);
                }
                cursor = Some(next.to_owned());
            }
        }
    }
    Ok(ids)
}

fn priced(session: &Value, (since, through): Window) -> Reading<(u64, u64)> {
    if session["exit_code"] != 0 {
        return Err(INCOMPLETE);
    }
    let usage = &session["usage"];
    if usage["refresh_incomplete"] == true
        || usage["wait_incomplete"] == true
        || usage["capture_coverage"]["uncaptured_turns"]
            .as_u64()
            .unwrap_or(0)
            > 0
    {
        return Err(INCOMPLETE);
    }
    let rows = usage["breakdown"].as_array().ok_or(BAD)?;
    if usage["breakdown_count"].as_u64() != Some(rows.len() as u64) {
        return Err(INCOMPLETE);
    }
    let (mut long, mut total) = (0u64, 0u64);
    for row in rows {
        let stamp =
            careerbrew_vault::clock::aware_at(row["timestamp"].as_str().ok_or(BAD)?).ok_or(BAD)?;
        if !(since..=through).contains(&stamp.with_timezone(&Utc).date_naive()) {
            continue;
        }
        if usage["cost_source"] == "reported"
            || row["has_cost"] != true
            || row["recorded_cost_priced"] == true
        {
            return Err(UNPRICED);
        }
        row["message_ordinal"].as_u64().ok_or(BAD)?;
        let context = row["input_tokens"]
            .as_u64()
            .ok_or(BAD)?
            .checked_add(row["cache_creation_input_tokens"].as_u64().ok_or(BAD)?)
            .ok_or(BAD)?
            .checked_add(row["cache_read_input_tokens"].as_u64().ok_or(BAD)?)
            .ok_or(BAD)?;
        let cost = row["cost"]["microdollars"].as_u64().ok_or(UNPRICED)?;
        total = total.checked_add(cost).ok_or(BAD)?;
        if context > CONTEXT_LIMIT {
            long = long.checked_add(cost).ok_or(BAD)?;
        }
    }
    Ok((long, total))
}

pub type Window = (NaiveDate, NaiveDate);

// Keep only fingerprints in the encrypted baseline. Never emit them in a report.
fn fingerprint(id: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(id.as_bytes()).into()
}

struct Chat {
    messages: u64,
    cost: Reading<(u64, u64)>,
    recent: Reading<bool>,
}

/// One command invocation. Keep only numeric readings and fingerprints after each batch.
pub struct Archive {
    chats: Vec<([u8; 32], Chat)>,
    comparison: Reading<()>,
}

impl Archive {
    pub fn load(
        window: Window,
        recent: Option<Window>,
        all: bool,
        read: impl Fn(&[&str]) -> Reading<Value>,
    ) -> Reading<Self> {
        let ids = sessions(window.0, window.1, &read)?;
        let later = match recent {
            Some(other) if other != window => sessions(other.0, other.1, &read),
            _ => Ok(BTreeMap::new()),
        };
        let in_recent = |id: &String| {
            recent == Some(window)
                || later
                    .as_ref()
                    .is_ok_and(|list| list.get(id).is_some_and(|n| *n >= 150))
        };
        let mut chats = Vec::new();
        let eligible: Vec<_> = ids
            .iter()
            .filter(|(id, messages)| {
                all || (**messages >= 150 && (recent.is_none() || in_recent(id)))
            })
            .collect();
        for chunk in eligible.chunks(16) {
            let mut args = vec![
                "session",
                "usage-batch",
                "--local",
                "--no-sync",
                "--json",
                "--",
            ];
            args.extend(chunk.iter().map(|(id, _)| id.as_str()));
            let usage = read(&args)?;
            let results = usage["results"]
                .as_array()
                .filter(|rows| rows.len() == chunk.len())
                .ok_or(BAD)?;
            for ((id, messages), session) in chunk.iter().copied().zip(results) {
                if session["requested_id"] != id.as_str() {
                    return Err(BAD);
                }
                let cost = priced(session, window);
                let shared = match recent {
                    Some(other) if other != window && in_recent(id) => {
                        priced(session, other).map(|(_, total)| total > 0)
                    }
                    _ => Ok(recent == Some(window)),
                };
                chats.push((
                    fingerprint(id),
                    Chat {
                        messages: *messages,
                        cost,
                        recent: shared,
                    },
                ));
            }
        }
        Ok(Self {
            chats,
            comparison: later.map(|_| ()),
        })
    }

    pub fn cost_per_merge(&self, delivered: u64) -> Reading<f64> {
        if delivered == 0 {
            return Err(NO_DELIVERY);
        }
        let mut sum = 0u64;
        for (_, chat) in &self.chats {
            sum = sum.checked_add(chat.cost?.1).ok_or(BAD)?;
        }
        if sum == 0 {
            return Err(NO_COST);
        }
        Ok(sum as f64 / 1_000_000.0 / delivered as f64)
    }

    pub fn freeze(&self) -> Reading<(f64, Value)> {
        self.comparison?;
        let mut cohort = BTreeSet::new();
        for (id, chat) in &self.chats {
            if chat.messages >= 150 && chat.recent? && chat.cost?.1 > 0 {
                cohort.insert(*id);
            }
        }
        if cohort.is_empty() {
            return Err(EMPTY);
        }
        Ok((
            self.share(&cohort)?,
            serde_json::to_value(cohort).map_err(|_| BAD)?,
        ))
    }

    pub fn current(&self, cohort: &Value) -> Reading<f64> {
        let saved: BTreeSet<[u8; 32]> =
            serde_json::from_value(cohort.clone()).map_err(|_| NO_BASELINE)?;
        if saved.is_empty() {
            return Err(NO_BASELINE);
        }
        self.share(&saved)
    }

    fn share(&self, cohort: &BTreeSet<[u8; 32]>) -> Reading<f64> {
        let (mut long, mut total) = (0u64, 0u64);
        for (id, chat) in &self.chats {
            if !cohort.contains(id) {
                continue;
            }
            let (part, all) = chat.cost?;
            long = long.checked_add(part).ok_or(BAD)?;
            total = total.checked_add(all).ok_or(BAD)?;
        }
        if total == 0 {
            return Err(NO_COST);
        }
        Ok(long as f64 / total as f64 * 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIRST: &str = "2026-01-05";
    const LAST: &str = "2026-01-06";

    fn quote(cost: u64, context: u64, ordinal: u64, timestamp: &str) -> Value {
        json!({"cost":{"microdollars":cost},"has_cost":true,
            "cache_creation_input_tokens":0,"cache_read_input_tokens":1000,
            "input_tokens":context - 1000,"message_ordinal":ordinal,"timestamp":timestamp})
    }

    fn batch() -> Value {
        json!({"results":[{"requested_id":"fixture","exit_code":0,"usage":{
            "has_cost":true, "cost_source":"computed", "breakdown_count":3,
            "breakdown":[
                quote(30, 150_000, 1, "2026-01-05T01:00:00Z"),
                quote(10, 150_001, 2, "2026-01-06T01:00:00Z"),
                quote(400, 200_000, 3, "2026-01-07T01:00:00Z")
            ]
        }}]})
    }

    #[test]
    fn a_missing_session_or_partial_usage_cannot_produce_a_share() {
        let first = FIRST.parse().unwrap();
        let last = LAST.parse().unwrap();

        let mut data = batch();
        data["results"][0]["exit_code"] = json!(2);
        assert_eq!(priced(&data["results"][0], (first, last)), Err(INCOMPLETE));
        let mut data = batch();
        data["results"][0]["usage"]["breakdown_count"] = json!(4);
        assert_eq!(priced(&data["results"][0], (first, last)), Err(INCOMPLETE));
        let mut data = batch();
        data["results"][0]["usage"]["has_cost"] = json!(false);
        data["results"][0]["usage"]["cost_source"] = Value::Null;
        data["results"][0]["usage"]["breakdown"][2]["has_cost"] = json!(false);
        assert_eq!(priced(&data["results"][0], (first, last)), Ok((10, 40)));
    }
}
