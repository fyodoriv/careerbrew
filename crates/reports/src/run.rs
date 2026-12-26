//! `review.run()`: measure, label and record. None means Python has to answer.

use crate::funnel::{application_rows, calibrate_readable, practice_pass_rate, score_separation};
use crate::review::{
    goals, learning, status, untimed_evidence, upkeep, Clock, Metrics, Num, Pairs, Reader,
};
use crate::stories::story_metrics;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::Path;

/// One goal as the review labels it.
pub struct Row {
    pub metric: String,
    pub value: Option<Num>,
    pub status: &'static str,
    pub goal: Pairs,
}

pub struct Review {
    pub values: Metrics,
    pub rows: Vec<Row>,
}

impl Review {
    pub fn pivots(&self) -> i64 {
        self.rows.iter().filter(|row| row.status == "PIVOT").count() as i64
    }
}

/// `review.measure(at)`: every metric in measure order, None for no data.
pub fn measure(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<Metrics> {
    measure_as(r, vault, clock, repo, true)
}

fn measure_as(
    r: &Reader,
    vault: &Context,
    clock: &Clock,
    repo: &Path,
    run_programs: bool,
) -> Option<Metrics> {
    let mut out = Metrics::new();
    out.extend(learning(r, vault, clock, repo)?);
    out.push((
        "practice_pass_rate",
        practice_pass_rate(&application_rows(r)?)?,
    ));
    out.extend(upkeep(r, clock)?);
    out.extend(story_metrics(r, vault, clock, repo)?);
    // Node runs last: an input Rust cannot read forwards before it starts.
    let separation = if run_programs {
        score_separation(&r.root, repo)?
    } else {
        calibrate_readable(&r.root, repo).then_some(None)?
    };
    out.insert(0, ("score_separation", separation));
    Some(out)
}

/// Whether `measure` ends on an evidence log with no time: each value before
/// it is served, so Python raises `ValueError` there.
pub fn stops_on_untimed_evidence(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> bool {
    let before = || {
        goals(r, repo)?;
        learning(r, vault, clock, repo)?;
        practice_pass_rate(&application_rows(r)?)?;
        untimed_evidence(r, clock)
    };
    before() == Some(true)
}

/// `review.run()` up to its writes: every read and every refusal.
pub fn evaluate(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<Review> {
    evaluate_as(r, vault, clock, repo, true)
}

/// `evaluate` as a check before the first write: it starts no program, so the
/// score separation has no value.
pub fn preflight(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<Review> {
    evaluate_as(r, vault, clock, repo, false)
}

fn evaluate_as(
    r: &Reader,
    vault: &Context,
    clock: &Clock,
    repo: &Path,
    run_programs: bool,
) -> Option<Review> {
    let goals = goals(r, repo)?;
    let values = measure_as(r, vault, clock, repo, run_programs)?;
    let mut rows = Vec::new();
    for (metric, goal) in goals {
        let value = values
            .iter()
            .find(|(n, _)| *n == metric)
            .and_then(|(_, v)| *v);
        let status = status(value, &goal)?;
        rows.push(Row {
            metric,
            value,
            status,
            goal,
        });
    }
    Some(Review { values, rows })
}

fn sorted_map(mut pairs: Vec<(String, Canon)>) -> Canon {
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Canon::Map(pairs.into_iter().map(|(k, v)| (Canon::Str(k), v)).collect())
}

/// The writes of `review.run()`: the `review.jsonl` row and `review.run`.
pub fn record(r: &Reader, clock: &Clock, review: &Review) -> Option<()> {
    let row = sorted_map(vec![
        (
            "at".into(),
            Canon::Str(clock.at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
        ),
        (
            "values".into(),
            sorted_map(
                review
                    .values
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), v.map_or(Canon::Null, Num::canon)))
                    .collect(),
            ),
        ),
        (
            "status".into(),
            sorted_map(
                review
                    .rows
                    .iter()
                    .map(|row| (row.metric.clone(), Canon::Str(row.status.into())))
                    .collect(),
            ),
        ),
    ]);
    r.store.append_jsonl(&r.path("review.jsonl"), &[row]).ok()?;
    careerbrew_tutor::emit(
        &r.root,
        "review.run",
        vec![
            ("status", Canon::Str("ok".into())),
            ("pivots", Canon::Int(review.pivots().into())),
        ],
    )
    .ok()?;
    Some(())
}
