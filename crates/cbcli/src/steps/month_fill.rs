//! `work proofs view monthly --month YYYY-MM --fill` (issue #6): the draft of
//! one month's row of a grading document. New in Rust. It reads the proof
//! store and the user's notes, changes no score and writes to no document.

use super::rust16::out;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_career::month_row::{self, Month, Note, When};
use careerbrew_setup::value::from_canon;
use careerbrew_vault::store::Store;
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::{json, Value};

fn fail(message: &str) -> Outcome {
    out(format!("error: {message} (breaks US-129)\n"), 2)
}

fn event(ctx: &Ctx) {
    use super::rust10::work::{emit, quote};
    emit(
        ctx,
        "work.proofs",
        &[("action", quote("fill")), ("status", quote("ok"))],
    );
}

fn rows(store: &Store, ctx: &Ctx, name: &str) -> Option<Vec<Value>> {
    let rows = store.read_jsonl(&ctx.root.join(name), false).ok()?;
    Some(rows.iter().map(from_canon).collect())
}

/// The day of a stamp in the user's zone: RFC 3339, Jira's `+0000`, or a date.
fn local_day(text: &str, zone: FixedOffset) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(text)
        .or_else(|_| DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f%z"))
        .map(|at| at.with_timezone(&zone).date_naive())
        .ok()
        .or_else(|| text.parse().ok())
}

/// The user's own notes of the month.
fn notes(evidence: &[Value], month: Month, zone: FixedOffset) -> Vec<Note> {
    evidence
        .iter()
        .filter(|row| row["kind"] == "note")
        .filter(|row| {
            row["at"]
                .as_str()
                .and_then(|at| local_day(at, zone))
                .is_some_and(|day| month.holds(day))
        })
        .filter_map(|row| {
            Some(Note {
                title: row["title"].as_str()?.to_owned(),
                links: row["links"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|link| link.as_str().map(str::to_owned))
                    .collect(),
            })
        })
        .collect()
}

pub(super) fn fill(args: &Parsed, ctx: &Ctx, store: &Store) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let show = ctx.business_visibility()?;
    let answer = answer(args, ctx, store, &terms, show)?;
    super::said(answer, &terms, super::Said::One)
}

fn answer(
    args: &Parsed,
    ctx: &Ctx,
    store: &Store,
    terms: &[String],
    show: bool,
) -> Option<Outcome> {
    let month = args.text("month").and_then(Month::parse);
    let (Some("monthly"), Some(month)) = (args.text("view"), month) else {
        return Some(fail("--fill needs the monthly view and --month YYYY-MM"));
    };
    let now = careerbrew_teacher::now_local(&ctx.root);
    let Some(when) = When::of(month, now.date_naive()) else {
        return Some(fail("only the current or the next month gets a plan row"));
    };
    let Some(records) = rows(store, ctx, "work/proofs/records.jsonl") else {
        return Some(fail("the proof store cannot be read"));
    };
    let Some(evidence) = rows(store, ctx, "work/evidence.jsonl") else {
        return Some(fail("the evidence log work/evidence.jsonl cannot be read"));
    };
    let notes = notes(&evidence, month, *now.offset());
    let row = month_row::row(month, when, &records, &notes);
    let text = if show {
        crate::say(row.text, terms)?
    } else {
        String::new()
    };
    event(ctx);
    if args.flag("json") {
        let data =
            json!({"month":month.name(),"sourced":row.sourced,"claims":row.claims,"row":text});
        return Some(out(format!("{data}\n"), 0));
    }
    Some(out(
        if show {
            text
        } else {
            format!(
                "month {}: {} of {} claims sourced (the row prints only in your own terminal or the web app)\n",
                month.name(),
                row.sourced,
                row.claims
            )
        },
        0,
    ))
}
