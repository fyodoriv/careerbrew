//! Read-only prior-session classification; status never implies completion.

use crate::{error, Result};
use chrono::{Datelike, Duration, NaiveDate};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const LIMIT: usize = 10_000;

fn id(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).is_some_and(|value| {
        value.len() == 32
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn day(value: Option<&Value>) -> Option<NaiveDate> {
    let value = value?.as_str()?;
    if value.len() != 10
        || value.bytes().enumerate().any(|(index, byte)| {
            if matches!(index, 4 | 7) {
                byte != b'-'
            } else {
                !byte.is_ascii_digit()
            }
        })
    {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|parsed| parsed.year() >= 1 && parsed.format("%Y-%m-%d").to_string() == value)
}

/// Select yesterday's sessions. The caller must supply a calendar date,
/// two slices and only strings for project IDs. Rust rejects the other
/// input types before the selector can inspect or echo them.
///
/// ```compile_fail,E0308
/// use careerbrew_sessions::prior_selection::select;
/// let _ = select(chrono::NaiveDateTime::MIN, &[], &[]);
/// ```
/// ```compile_fail,E0308
/// use careerbrew_sessions::prior_selection::select;
/// let _ = select(chrono::NaiveDate::MAX, &(), &[]);
/// ```
/// ```compile_fail,E0308
/// use careerbrew_sessions::prior_selection::select;
/// let _ = select(chrono::NaiveDate::MAX, &[], &());
/// ```
/// ```compile_fail,E0308
/// use careerbrew_sessions::prior_selection::select;
/// let _ = select(chrono::NaiveDate::MAX, &[], &[Some("1".repeat(32)), None]);
/// ```
pub fn select(today: NaiveDate, rows: &[Value], projects: &[String]) -> Result<Vec<Value>> {
    // Python dates start on 0001-01-01. Both today and yesterday must fit.
    if !(1..=9999).contains(&today.year())
        || (today.year() == 1 && today.ordinal() == 1)
        || rows.len() > LIMIT
        || projects.len() > LIMIT
        || projects.iter().any(|value| !id(Some(&json!(value))))
    {
        return Err(error("ValueError", "invalid selection input"));
    }
    let yesterday = today - Duration::days(1);
    let mut project_counts = BTreeMap::<&str, usize>::new();
    for project in projects {
        *project_counts.entry(project).or_default() += 1;
    }
    let mut record_counts = BTreeMap::<&str, usize>::new();
    for row in rows {
        if let Some(record) = row
            .get("record_id")
            .and_then(Value::as_str)
            .filter(|value| {
                value.len() == 32
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
        {
            *record_counts.entry(record).or_default() += 1;
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let mut outcome = "attention";
        let mut reason = "invalid_row";
        if row.is_object() {
            let row_day = day(row.get("day"));
            let record = row.get("record_id");
            let project = row.get("project_incarnation").and_then(Value::as_str);
            if row_day.is_none() {
                reason = "invalid_day";
            } else if !id(record) {
                reason = "invalid_record_id";
            } else if record_counts.get(record.and_then(Value::as_str).expect("valid id"))
                != Some(&1)
            {
                reason = "duplicate_record_id";
            } else if !id(row.get("project_incarnation")) {
                reason = "invalid_project_id";
            } else if project_counts.get(project.expect("valid project")) != Some(&1) {
                reason = "unknown_project_id";
            } else if row_day != Some(yesterday) {
                outcome = "out_of_day";
                reason = "outside_day";
            } else {
                outcome = "candidate";
                reason = "prior_day";
            }
        }
        out.push(json!({"index": index, "outcome": outcome, "reason": reason}));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn invalid(today: NaiveDate, rows: &[Value], projects: &[String]) {
        let error = select(today, rows, projects).unwrap_err();
        assert_eq!(error.class, "ValueError");
        assert_eq!(error.message, "invalid selection input");
    }

    #[test]
    fn today_needs_a_previous_day_in_the_python_calendar() {
        for day in [
            date(1, 1, 1),
            date(0, 12, 31),
            date(10_000, 1, 1),
            NaiveDate::MIN,
        ] {
            invalid(day, &[], &[]);
        }
        for day in [date(1, 1, 2), date(9999, 12, 31)] {
            assert!(select(day, &[], &[]).unwrap().is_empty());
        }
    }

    #[test]
    fn year_zero_is_an_invalid_row_day() {
        let row = json!({"day":"0000-12-31","record_id":"a".repeat(32),"project_incarnation":"1".repeat(32)});
        let result = select(date(1, 1, 2), &[row], &["1".repeat(32)]).unwrap();
        assert_eq!(
            result,
            [json!({"index":0,"outcome":"attention","reason":"invalid_day"})]
        );
    }
    fn row(day: &str) -> Value {
        json!({"day":day,"record_id":"a".repeat(32),"project_incarnation":"1".repeat(32)})
    }

    fn check(today: NaiveDate, rows: &[Value], projects: &[String], expected: &[(&str, &str)]) {
        let before = (rows.to_vec(), projects.to_vec());
        let answer = select(today, rows, projects).unwrap();
        let want:Vec<_> = expected.iter().enumerate().map(|(index,(outcome,reason))|
            json!({"index":index,"outcome":outcome,"reason":reason})
        ).collect();
        assert_eq!(answer, want);
        assert_eq!(rows, before.0);
        assert_eq!(projects, before.1);
        assert!(!format!("{answer:?}").contains("SYNTHCANARY"));
    }

    const PRIOR: (&str, &str) = ("candidate", "prior_day");
    const OUT: (&str, &str) = ("out_of_day", "outside_day");
    const DUPLICATE: (&str, &str) = ("attention", "duplicate_record_id");
    const INVALID_DAY: (&str, &str) = ("attention", "invalid_day");

    #[test]
    fn only_calendar_days_matter_even_when_a_session_looks_done() {
        let today = date(2026, 11, 7);
        let projects = ["1".repeat(32)];
        let prior = row("2026-11-06");
        for extra in [
            json!({}),
            json!({"ended":"yes","handoff":"SYNTHCANARY"}),
            json!({"status":"idle"}),
            json!({"status":"blocked"}),
            json!({"status":"done","pending":true}),
        ] {
            let mut item = prior.clone();
            item.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            check(today, &[item], &projects, &[PRIOR]);
        }
        for day in ["2026-11-07", "2026-11-05", "2026-11-08"] {
            check(today, &[row(day)], &projects, &[OUT]);
        }
        for day in ["2026-02-29", "2026-1-06"] {
            check(today, &[row(day)], &projects, &[INVALID_DAY]);
        }
        for (day, previous) in [
            (date(2024, 3, 1), "2024-02-29"),
            (date(2027, 1, 1), "2026-12-31"),
            (date(1, 1, 2), "0001-01-01"),
            (date(9999, 12, 31), "9999-12-30"),
        ] {
            check(day, &[row(previous)], &projects, &[PRIOR]);
        }
    }

    #[test]
    fn invalid_fields_and_duplicate_ids_have_stable_priority() {
        let today = date(2026, 11, 7);
        let project = "1".repeat(32);
        let projects = std::slice::from_ref(&project);
        let prior = row("2026-11-06");
        let mut unknown = prior.clone();
        unknown["project_incarnation"] = json!("2".repeat(32));
        let mut short = prior.clone();
        short["project_incarnation"] = json!("short");
        let mut upper = prior.clone();
        upper["record_id"] = json!("A".repeat(32));
        let mut invalid_today = row("2026-11-07");
        invalid_today["record_id"] = json!("bad");
        for (item, reason) in [
            (Value::Null, "invalid_row"),
            (json!({"day":"2026-11-06"}), "invalid_record_id"),
            (unknown.clone(), "unknown_project_id"),
            (short, "invalid_project_id"),
            (upper, "invalid_record_id"),
            (invalid_today, "invalid_record_id"),
        ] {
            check(today, &[item], projects, &[("attention", reason)]);
        }
        for second in [unknown, row("2026-11-07")] {
            check(
                today,
                &[prior.clone(), second],
                projects,
                &[DUPLICATE, DUPLICATE],
            );
        }
        check(
            today,
            &[row("2026-02-29"), prior.clone()],
            projects,
            &[INVALID_DAY, DUPLICATE],
        );
        check(
            today,
            &[prior],
            &[project.clone(), project],
            &[("attention", "unknown_project_id")],
        );
    }

    #[test]
    fn waiting_is_repeatable_and_reversing_input_preserves_its_order() {
        let today = date(2026, 11, 7);
        let projects = ["1".repeat(32)];
        let mut prior = row("2026-11-06");
        prior["status"] = json!("waiting");
        prior["extra"] = json!({"note":["SYNTHCANARY"]});
        let mut current = row("2026-11-07");
        current["record_id"] = json!("b".repeat(32));
        let mut items = [prior, current];
        check(today, &items, &projects, &[PRIOR, OUT]);
        check(today, &items, &projects, &[PRIOR, OUT]);
        items.reverse();
        check(today, &items, &projects, &[OUT, PRIOR]);
    }

    #[test]
    fn malformed_projects_and_both_input_limits_give_a_fixed_error() {
        let today = date(2026, 11, 7);
        invalid(today, &[], &["1".repeat(32), "bad".to_owned()]);
        let rows = vec![Value::Null; 10_001];
        let projects = vec!["1".repeat(32); 10_001];
        invalid(today, &rows, &[]);
        invalid(today, &[], &projects);
        assert_eq!(
            select(today, &rows[..10_000], &projects[..10_000])
                .unwrap()
                .len(),
            10_000
        );
    }
}
