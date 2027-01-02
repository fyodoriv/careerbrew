//! `GET /api/review` (#1280, `server.review`): `review.run()` over the reports
//! library. Every read and every refusal comes first: None becomes
//! `BAD_REVIEW` in the server. The `review.jsonl` row and `review.run`
//! are written last, so a failed write answers 500 and forwards nothing.

use crate::acts::canon_j;
use crate::json::{obj, s, J};
use crate::views::Answer;
use careerbrew_reports::review::{get, Clock, Num, Reader};
use careerbrew_reports::run::{evaluate, record, Row};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use std::path::Path;

pub const BAD_REVIEW: &str = "The review cannot be built, so check goals.yaml, tutor/attempts.jsonl, metrics.jsonl and work/evidence.jsonl with careerbrew data show.";

fn number(value: Num) -> J {
    match value {
        Num::Float(x) if !x.is_finite() => J::Null,
        other => J::Num(other.text()),
    }
}

/// One row, in the key order Python builds it.
fn row(row: &Row) -> Option<J> {
    let stored = |key: &str, default: Canon| canon_j(get(&row.goal, key).unwrap_or(&default));
    let empty = || Canon::Str(String::new());
    let action = if row.status == "PIVOT" {
        stored("pivot_action", empty())?
    } else {
        s("")
    };
    Some(obj(vec![
        ("metric", s(row.metric.clone())),
        ("value", row.value.map_or(J::Null, number)),
        ("status", s(row.status)),
        ("success", stored("success", Canon::Null)?),
        ("pivot", stored("pivot", Canon::Null)?),
        (
            "higher_is_better",
            stored("higher_is_better", Canon::Bool(true))?,
        ),
        ("question", stored("question", empty())?),
        ("action", action),
    ]))
}

pub fn read(ctx: &Context, repo: &Path) -> Option<Answer> {
    let reader = Reader {
        store: ctx.store(),
        root: ctx.root.clone(),
    };
    let clock = Clock::now(&ctx.root)?;
    let review = evaluate(&reader, ctx, &clock, repo)?;
    let rows: Vec<J> = review.rows.iter().map(row).collect::<Option<_>>()?;
    if record(&reader, &clock, &review).is_none() {
        return Some(Err((500, "the review could not be saved".into())));
    }
    Some(Ok(obj(vec![("metrics", J::List(rows))])))
}

/// Today reads the last saved decision. Calling `read` would run a review
/// and write a new history entry each time the server warms Today.
pub(crate) fn last_notice(store: &Store<'_>) -> Option<&'static str> {
    use careerbrew_vault::atomic::StoreError;
    let history = match store.read_text_beneath(Path::new("review.jsonl")) {
        Ok(text) => text,
        Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return Some("unreadable"),
    };
    let last = history.lines().rfind(|line| !line.trim().is_empty())?;
    match saved_pivot(last) {
        Some(true) => Some("pivot"),
        Some(false) => None,
        None => Some("unreadable"),
    }
}

// A damaged last entry must not revive an older recommendation.
fn saved_pivot(line: &str) -> Option<bool> {
    let row: serde_json::Value = serde_json::from_str(line).ok()?;
    careerbrew_vault::clock::aware_at(row["at"].as_str()?)?;
    let values = row["values"].as_object()?;
    if values.values().any(|v| !v.is_null() && !v.is_number()) {
        return None;
    }
    let mut pivot = false;
    for (metric, status) in row["status"].as_object()? {
        match status.as_str()? {
            "no-data" if values.get(metric).is_none_or(serde_json::Value::is_null) => {}
            state @ ("PIVOT" | "WATCH" | "KEEP") => {
                values.get(metric)?.as_number()?;
                pivot |= state == "PIVOT";
            }
            _ => return None,
        }
    }
    Some(pivot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_missing_measurement_cannot_have_a_value() {
        let last = |values: &str| {
            saved_pivot(&format!(
                r#"{{"at":"2026-10-19T09:00:00+00:00","status":{{"a":"PIVOT","b":"no-data"}},"values":{values}}}"#
            ))
        };
        assert_eq!(last(r#"{"a":4}"#), Some(true));
        assert_eq!(last(r#"{"a":4,"b":null}"#), Some(true));
        assert_eq!(last(r#"{"a":4,"b":7}"#), None);
        assert_eq!(last(r#"{"a":4,"other":"broken"}"#), None);
    }

    #[test]
    fn today_reads_only_the_latest_review_without_writing() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("data");
        fs::create_dir(&root).unwrap();
        let key = home.path().join("key");
        let keys = |create| careerbrew_vault::synthetic::key_for_data(&root, &key, create);
        let store = Store::new(&root, true, &keys);
        let path = root.join("review.jsonl");
        assert_eq!(last_notice(&store), None);
        assert!(!path.exists() && !key.exists());
        let pivot =
            r#"{"at":"2026-10-19T09:00:00+00:00","status":{"ratio":"PIVOT"},"values":{"ratio":3}}"#;
        let clear = pivot.replace("PIVOT", "WATCH");
        store
            .write_text(&path, &format!("{clear}\n{pivot}\n"))
            .unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(last_notice(&store), Some("pivot"));
        assert_eq!(fs::read(&path).unwrap(), before);
        store
            .write_text(&path, &format!("{pivot}\n{clear}\n"))
            .unwrap();
        assert_eq!(last_notice(&store), None);
        for bad in [
            "{",
            "[]",
            "42",
            "null",
            r#"{"status":{"fake":"PIVOT"}}"#,
            &pivot.replace("PIVOT", "unknown"),
            &pivot.replace("+00:00", ""),
            &pivot.replace("2026-10-19", "bad"),
        ] {
            store
                .write_text(&path, &format!("{pivot}\n{bad}\n"))
                .unwrap();
            assert_eq!(last_notice(&store), Some("unreadable"));
        }
        let other = home.path().join("other");
        fs::rename(&path, &other).unwrap();
        fs::write(&other, pivot).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert_eq!(last_notice(&store), Some("unreadable"));
    }
}
