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
