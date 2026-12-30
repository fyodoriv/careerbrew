//! Read priced calls from the same local archive and cohort for both periods.

use chrono::{NaiveDate, Utc};
use serde_json::Value;
use std::collections::BTreeSet;

const CONTEXT_LIMIT: u64 = 150_000;
const SESSION_LIMIT: usize = 4_000;

fn sessions(
    since: NaiveDate,
    through: NaiveDate,
    read: &impl Fn(&[&str]) -> Option<Value>,
) -> Option<BTreeSet<String>> {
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
        "150",
        "--limit",
        "500",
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
        for row in page["sessions"].as_array()? {
            let id = row["id"]
                .as_str()
                .filter(|id| !id.is_empty() && !id.starts_with('-'))?;
            if row["message_count"].as_u64()? < 150 || !ids.insert(id.to_owned()) {
                return None;
            }
        }
        if ids.len() > SESSION_LIMIT {
            return None;
        }
        match page.get("next_cursor") {
            None | Some(Value::Null) => break,
            Some(value) => {
                let next = value.as_str()?;
                if next.is_empty() {
                    break;
                }
                if !cursors.insert(next.to_owned()) {
                    return None;
                }
                cursor = Some(next.to_owned());
            }
        }
    }
    Some(ids)
}

fn batch_costs(
    batch: &Value,
    ids: &[&str],
    since: NaiveDate,
    through: NaiveDate,
) -> Option<(u64, u64)> {
    let sessions = batch["results"].as_array()?;
    if sessions.len() != ids.len() {
        return None;
    }
    let mut total = 0u64;
    let mut long = 0u64;
    for (session, id) in sessions.iter().zip(ids) {
        if session["requested_id"] != *id || session["exit_code"] != 0 {
            return None;
        }
        let usage = &session["usage"];
        if usage["refresh_incomplete"] == true
            || usage["wait_incomplete"] == true
            || usage["cost_source"] == "reported"
            || usage["capture_coverage"]["uncaptured_turns"]
                .as_u64()
                .unwrap_or(0)
                > 0
        {
            return None;
        }
        let rows = usage["breakdown"].as_array()?;
        if usage["breakdown_count"].as_u64()? != rows.len() as u64 {
            return None;
        }
        for row in rows {
            let timestamp = careerbrew_vault::clock::aware_at(row["timestamp"].as_str()?)?;
            let day = timestamp.with_timezone(&Utc).date_naive();
            if !(since..=through).contains(&day) {
                continue;
            }
            if row["has_cost"] != true
                || row["recorded_cost_priced"] == true
                || row["message_ordinal"].as_u64().is_none()
            {
                return None;
            }
            let context = row["input_tokens"]
                .as_u64()?
                .checked_add(row["cache_creation_input_tokens"].as_u64()?)?
                .checked_add(row["cache_read_input_tokens"].as_u64()?)?;
            let cost = row["cost"]["microdollars"].as_u64()?;
            total = total.checked_add(cost)?;
            if context > CONTEXT_LIMIT {
                long = long.checked_add(cost)?;
            }
        }
    }
    Some((long, total))
}

pub(super) fn long_chat_percent(
    since: NaiveDate,
    through: NaiveDate,
    read: impl Fn(&[&str]) -> Option<Value>,
) -> Option<f64> {
    if since > through {
        return None;
    }
    let ids = sessions(since, through, &read)?;
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    let (mut long, mut total) = (0u64, 0u64);
    for ids in ids.chunks(16) {
        let mut args = vec![
            "session",
            "usage-batch",
            "--local",
            "--no-sync",
            "--json",
            "--",
        ];
        args.extend_from_slice(ids);
        let (batch_long, batch_total) = batch_costs(&read(&args)?, ids, since, through)?;
        long = long.checked_add(batch_long)?;
        total = total.checked_add(batch_total)?;
    }
    (total > 0).then(|| long as f64 / total as f64 * 100.0)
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
    fn chats_present_in_only_one_window_do_not_change_the_share() {
        let first = FIRST.parse().unwrap();
        let last = LAST.parse().unwrap();
        let read = |args: &[&str]| {
            Some(if args[1] == "list" {
                assert!(args
                    .windows(2)
                    .any(|pair| pair == ["--min-messages", "150"]));
                assert!(!args.contains(&"--include-children"));
                let extra = if args[5] == FIRST {
                    "only-start"
                } else {
                    "only-current"
                };
                json!({"sessions":[{"id":"fixture", "message_count":150},
                    {"id":extra,"message_count":151}]})
            } else {
                assert!(args.ends_with(&["--", "fixture"]));
                batch()
            })
        };
        let next = last.succ_opt().unwrap();
        let (start, cohort) = freeze((first, last), (next, next), read).unwrap();
        assert_eq!(start, 25.0);
        assert_eq!(current((next, next), &cohort, read), Some(100.0));
    }

    #[test]
    fn a_missing_session_or_partial_usage_cannot_produce_a_share() {
        let first = FIRST.parse().unwrap();
        let last = LAST.parse().unwrap();
        let ids = ["fixture"];
        let mut data = batch();
        data["results"][0]["exit_code"] = json!(2);
        assert_eq!(batch_costs(&data, &ids, first, last), None);
        let mut data = batch();
        data["results"][0]["usage"]["breakdown_count"] = json!(4);
        assert_eq!(batch_costs(&data, &ids, first, last), None);
        let mut data = batch();
        data["results"][0]["usage"]["has_cost"] = json!(false);
        data["results"][0]["usage"]["cost_source"] = Value::Null;
        data["results"][0]["usage"]["breakdown"][2]["has_cost"] = json!(false);
        assert_eq!(batch_costs(&data, &ids, first, last), Some((10, 40)));
    }
}
