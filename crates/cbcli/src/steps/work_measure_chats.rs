//! Read priced calls from the same local archive and cohort for both periods.

use chrono::{NaiveDate, Utc};
use serde_json::Value;
use std::collections::BTreeSet;

pub type Reading<T> = Result<T, &'static str>;
pub const BAD: &str = "unreadable chat answer. Check AgentsView and retry";
pub const MISSING: &str = "chat program missing. Install AgentsView and retry";
pub const TIMEOUT: &str = "chat archive did not finish in time. Wait a few minutes and retry";
pub const NO_COST: &str = "no priced calls. Check the archive dates and retry";
pub const NO_DELIVERY: &str = "no complete delivery list. Refresh the S29 receipt and retry";
pub const ZERO_DELIVERIES: &str = "no deliveries in this period. Check again after a merge";
pub const NO_BASELINE: &str = "no saved chat group. Run --save-baseline with the frozen inputs";
const EMPTY: &str = "no shared chats with priced calls. Check both periods and retry";
// Above this percentage, missing prices make both period estimates unreliable.
const MAX_UNPRICED_PERCENT: u64 = 5;
const UNPRICED: &str = "more than 5% of tokens have no price. Refresh local pricing and retry";
const WEEK_UNPRICED: &str =
    "more than 5% of tokens in the last seven days have no price. Refresh local pricing and retry";
const IDLE: &str = "no saved chat was active in this period";
const INCOMPLETE: &str = "incomplete chat usage. Refresh the local archive and retry";

const CONTEXT_LIMIT: u64 = 150_000;
const SESSION_LIMIT: usize = 4_000;

#[derive(Clone, Copy)]
enum Group {
    Long,
    Short,
}

fn sessions(
    since: NaiveDate,
    through: NaiveDate,
    group: Group,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<BTreeSet<String>> {
    let first = since.to_string();
    let last = through.to_string();

    let (filter, count) = match group {
        Group::Long => ("--min-messages", "150"),
        Group::Short => ("--max-messages", "149"),
    };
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
        filter,
        count,
        "--limit",
        "100",
    ];
    let mut ids = BTreeSet::new();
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
            let messages = row["message_count"].as_u64().ok_or(BAD)?;
            if (messages >= 150) != matches!(group, Group::Long) || !ids.insert(id.to_owned()) {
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

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Coverage {
    tokens: u64,
    missing: u64,
    chats: usize,
}

impl Coverage {
    fn add(&mut self, other: Self) -> Reading<()> {
        self.tokens = self.tokens.checked_add(other.tokens).ok_or(BAD)?;
        self.missing = self.missing.checked_add(other.missing).ok_or(BAD)?;
        self.chats += other.chats;
        Ok(())
    }

    fn check(self) -> Reading<()> {
        if u128::from(self.missing) * 100
            > u128::from(self.tokens) * u128::from(MAX_UNPRICED_PERCENT)
        {
            return Err(UNPRICED);
        }
        Ok(())
    }
}

fn priced(session: &Value, (since, through): Window) -> Reading<(u64, u64, Coverage)> {
    // AgentsView distinguishes a valid session with no figures from a failed lookup.
    if session["exit_code"] == 3 {
        return Ok((0, 0, Coverage::default()));
    }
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
    let mut coverage = Coverage::default();
    for row in rows {
        let stamp =
            careerbrew_vault::clock::aware_at(row["timestamp"].as_str().ok_or(BAD)?).ok_or(BAD)?;
        if !(since..=through).contains(&stamp.with_timezone(&Utc).date_naive()) {
            continue;
        }
        row["message_ordinal"].as_u64().ok_or(BAD)?;
        let context = row["input_tokens"]
            .as_u64()
            .ok_or(BAD)?
            .checked_add(row["cache_creation_input_tokens"].as_u64().ok_or(BAD)?)
            .ok_or(BAD)?
            .checked_add(row["cache_read_input_tokens"].as_u64().ok_or(BAD)?)
            .ok_or(BAD)?;
        let output = match row.get("output_tokens") {
            Some(n) => n.as_u64().ok_or(BAD)?,
            None => 0,
        };
        let tokens = context.checked_add(output).ok_or(BAD)?;
        coverage.tokens = coverage.tokens.checked_add(tokens).ok_or(BAD)?;
        let Some(cost) = row["cost"]["microdollars"].as_u64().filter(|_| {
            usage["cost_source"] != "reported"
                && row["has_cost"] == true
                && row["recorded_cost_priced"] != true
        }) else {
            coverage.chats = 1;
            coverage.missing = coverage.missing.checked_add(tokens).ok_or(BAD)?;
            continue;
        };
        total = total.checked_add(cost).ok_or(BAD)?;
        if context > CONTEXT_LIMIT {
            long = long.checked_add(cost).ok_or(BAD)?;
        }
    }
    Ok((long, total, coverage))
}

pub type Window = (NaiveDate, NaiveDate);

pub(super) fn window_reason((first, last): Window, reason: &'static str) -> &'static str {
    if (last - first).num_days() != 6 {
        return reason;
    }
    match reason {
        ZERO_DELIVERIES => "no deliveries in the last seven days. Check again after a merge",
        IDLE => "no saved chat was active in the last seven days",
        UNPRICED => WEEK_UNPRICED,
        _ => reason,
    }
}

// Keep only fingerprints in the encrypted baseline. Never emit them in a report.
fn fingerprint(id: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(id.as_bytes()).into()
}

struct Chat {
    cost: Reading<(u64, u64)>,
    recent: Reading<bool>,
}

/// One command invocation. Keep only numeric readings and fingerprints after each batch.
pub struct Archive {
    chats: Vec<([u8; 32], Chat)>,
    comparison: Reading<()>,
    short_cost: Reading<u64>,
    coverage: Coverage,
}

pub struct CurrentShare {
    pub not_listed: usize,
    pub percent: Reading<f64>,
}

fn usage(
    ids: &[&String],
    read: &impl Fn(&[&str]) -> Reading<Value>,
    mut visit: impl FnMut(&str, &Value) -> Reading<()>,
) -> Reading<()> {
    for chunk in ids.chunks(16) {
        let mut args = vec![
            "session",
            "usage-batch",
            "--local",
            "--no-sync",
            "--json",
            "--",
        ];
        args.extend(chunk.iter().map(|id| id.as_str()));
        let answer = read(&args)?;
        let results = answer["results"]
            .as_array()
            .filter(|rows| rows.len() == chunk.len())
            .ok_or(BAD)?;
        for (id, session) in chunk.iter().zip(results) {
            if session["requested_id"] != id.as_str() {
                return Err(BAD);
            }
            visit(id, session)?;
        }
    }
    Ok(())
}

fn short_cost(
    window: Window,
    long: &BTreeSet<String>,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<(u64, Coverage)> {
    let ids = sessions(window.0, window.1, Group::Short, read)?;
    if !ids.is_disjoint(long) {
        return Err(BAD);
    }
    let mut total = 0u64;
    let mut coverage = Coverage::default();
    usage(&ids.iter().collect::<Vec<_>>(), read, |_, session| {
        let (_, cost, counts) = priced(session, window)?;
        coverage.add(counts)?;
        total = total.checked_add(cost).ok_or(BAD)?;
        Ok(())
    })?;
    Ok((total, coverage))
}

impl Archive {
    pub fn load(
        window: Window,
        recent: Option<Window>,
        all: bool,
        read: impl Fn(&[&str]) -> Reading<Value>,
    ) -> Reading<Self> {
        let ids = sessions(window.0, window.1, Group::Long, &read)?;
        let later = match recent {
            Some(other) if other != window => sessions(other.0, other.1, Group::Long, &read),
            _ => Ok(BTreeSet::new()),
        };
        let in_recent =
            |id: &str| recent == Some(window) || later.as_ref().is_ok_and(|list| list.contains(id));
        let mut chats = Vec::new();
        let mut coverage = Coverage::default();
        let mut recent_coverage = Coverage::default();
        let eligible: Vec<_> = ids
            .iter()
            .filter(|id| all || recent.is_none() || in_recent(id))
            .collect();
        usage(&eligible, &read, |id, session| {
            let cost = priced(session, window).and_then(|(long, total, counts)| {
                coverage.add(counts)?;
                Ok((long, total))
            });
            let shared = match recent {
                Some(other) if other != window && in_recent(id) => {
                    priced(session, other).and_then(|(_, total, counts)| {
                        // Count every overlapping chat toward the weekly limit, even without priced calls.
                        recent_coverage.add(counts)?;
                        Ok(total > 0)
                    })
                }
                _ => Ok(recent == Some(window)),
            };
            chats.push((
                fingerprint(id),
                Chat {
                    cost,
                    recent: shared,
                },
            ));
            Ok(())
        })?;
        // Preserve the long-chat group if short-chat cost and coverage are unavailable.
        let short_cost = if all {
            short_cost(window, &ids, &read).and_then(|(cost, counts)| {
                coverage.add(counts)?;
                Ok(cost)
            })
        } else {
            Err(NO_DELIVERY)
        };
        Ok(Self {
            chats,
            comparison: later.and_then(|_| recent_coverage.check().map_err(|_| WEEK_UNPRICED)),
            short_cost,
            coverage,
        })
    }

    pub(super) fn report_coverage(&self, report: &mut Value) {
        let counts = self.coverage;
        if self.short_cost.is_ok()
            && self.chats.iter().all(|(_, chat)| chat.cost.is_ok())
            && counts.tokens > 0
        {
            report["unpriced_chats"] = counts.chats.into();
            report["unpriced_token_percent"] =
                (100.0 * counts.missing as f64 / counts.tokens as f64).into();
        }
    }

    pub fn cost_per_merge(&self, delivered: u64) -> Reading<f64> {
        if delivered == 0 {
            return Err(ZERO_DELIVERIES);
        }
        let mut sum = self.short_cost?;
        self.coverage.check()?;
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
        self.coverage.check()?;
        let mut cohort = BTreeSet::new();
        for (id, chat) in &self.chats {
            if chat.recent? && chat.cost?.1 > 0 {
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

    pub fn current(&self, cohort: &Value) -> Reading<CurrentShare> {
        let saved: BTreeSet<[u8; 32]> =
            serde_json::from_value(cohort.clone()).map_err(|_| NO_BASELINE)?;
        if saved.is_empty() {
            return Err(NO_BASELINE);
        }
        // The date filter omits idle chats. Only listed members can add cost.
        let listed = self
            .chats
            .iter()
            .filter(|(id, _)| saved.contains(id))
            .count();
        Ok(CurrentShare {
            not_listed: saved.len() - listed,
            percent: if listed == 0 {
                Err(IDLE)
            } else {
                self.share(&saved)
            },
        })
    }

    fn share(&self, cohort: &BTreeSet<[u8; 32]>) -> Reading<f64> {
        self.coverage.check()?;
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
        assert_eq!(
            priced(&data["results"][0], (first, last)),
            Ok((
                10,
                40,
                Coverage {
                    tokens: 300_001,
                    ..Coverage::default()
                }
            ))
        );
    }
}
