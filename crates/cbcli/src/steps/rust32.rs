//! `work check add|done|list` (US-138): recurring checks, from
//! `careerbrew_projects::checks`.
//!
//! These live only here: the Python fallback runs this program.
use super::{recovery, said, Ctx, Said};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_projects::checks;
use chrono::NaiveDate;
use serde_json::{json, Value};

/// The route keys this module serves.
pub const COMMANDS: &[&str] = &["work.check.add", "work.check.done", "work.check.list"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-32",
    commands: COMMANDS,
    run,
};

fn done(stdout: String) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    }
}

fn failed(error: careerbrew_projects::ProjectError) -> Outcome {
    let message = if error.class == "CheckError" {
        error.message
    } else {
        "the check records could not be read or saved".to_owned()
    };
    recovery(&format!("{message} (breaks US-138)"))
}

fn screen(listing: &checks::Listing, rows: &[&checks::Row], show: bool, due_only: bool) -> String {
    let mut out = String::new();
    for row in rows {
        let day = |value: Option<NaiveDate>| value.map_or("-".to_owned(), |d| d.to_string());
        out.push_str(&format!(
            "{:<8} {}  every {}  last {}  next {}  {} pending\n",
            row.state.word(),
            row.name,
            row.every,
            day(row.last),
            day(row.next_due),
            row.pending.len()
        ));
        if !show {
            continue;
        }
        for (label, text) in [
            ("about", &row.about),
            ("link", &row.link),
            ("project", &row.project),
            ("result", &row.result),
            ("evidence", &row.evidence),
        ] {
            if !text.is_empty() {
                out.push_str(&format!("    {label}: {text}\n"));
            }
        }
        for item in &row.pending {
            out.push_str(&format!("    pending: {item}\n"));
        }
    }
    if rows.is_empty() {
        out.push_str(if due_only && !listing.rows.is_empty() {
            "no check is due\n"
        } else {
            "no checks yet: careerbrew work check add <name> --every 1w\n"
        });
    } else if !show {
        out.push_str("(results and pending items hidden; run in your terminal)\n");
    }
    if listing.skipped > 0 {
        out.push_str(&format!(
            "{} plugin entry(s) skipped: a check holds name, every, about, link, project and last_known only\n",
            listing.skipped
        ));
    }
    out
}

/// Every text in `value` with the sensitive terms hidden, as `say` hides them.
fn redacted(value: Value, terms: &[String]) -> Value {
    match value {
        Value::String(text) => Value::String(careerbrew_policy::outputs::redact(&text, terms)),
        Value::Array(items) => items.into_iter().map(|v| redacted(v, terms)).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, v)| (key, redacted(v, terms)))
            .collect(),
        other => other,
    }
}

/// Runs one of `COMMANDS`; None refuses (exit 64).
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let today = careerbrew_teacher::now_local(&ctx.root).date_naive();
    let show = ctx.business_visibility()?;
    // Read the terms before any write. The owner's web views, and the Python
    // planner that redacts its own output, ask for the text as it is stored.
    let raw = std::env::var_os("CAREERBREW_NATIVE_RAW").is_some_and(|v| v == "1");
    let terms = if raw || super::owner_ui() {
        Vec::new()
    } else {
        ctx.say_terms()?
    };
    // A refusal names what was typed, so it is redacted like any other line.
    let refused = |outcome: Outcome| said(outcome, &terms, Said::Lines);
    let text = |key: &str| args.text(key).unwrap_or_default();
    let line = match name {
        "work.check.add" => {
            let given = checks::Definition {
                name: text("name"),
                every: text("every"),
                about: text("about"),
                link: text("link"),
                project: text("project"),
            };
            match checks::add(&ctx.root, &given) {
                Ok(new) => format!(
                    "{} the check {}, every {}\n",
                    if new { "added" } else { "updated" },
                    given.name.trim(),
                    given.every.trim()
                ),
                Err(error) => return refused(failed(error)),
            }
        }
        "work.check.done" => {
            let at = match args.text("at") {
                Some(day) => match day.parse::<NaiveDate>() {
                    Ok(day) => day,
                    Err(_) => {
                        return Some(recovery(
                            "--at takes a date like 2026-05-04 (breaks US-138)",
                        ))
                    }
                },
                None => today,
            };
            let pending = args.list("pending");
            match checks::done(&ctx.root, text("name"), at, text("result"), pending, today) {
                Ok(next) => format!(
                    "recorded {} on {at}: {} pending, next due {}\n",
                    text("name").trim(),
                    pending.len(),
                    next.map_or("-".to_owned(), |day| day.to_string())
                ),
                Err(error) => return refused(failed(error)),
            }
        }
        "work.check.list" => {
            // The Python day plan and log name their day here (US-138).
            let day = std::env::var("CAREERBREW_CHECK_DAY")
                .ok()
                .and_then(|day| day.parse::<NaiveDate>().ok())
                .unwrap_or(today);
            let listing = match checks::list(&ctx.root, day) {
                Ok(listing) => listing,
                Err(error) => return refused(failed(error)),
            };
            let due_only = args.flag("due");
            let rows: Vec<&checks::Row> = listing
                .rows
                .iter()
                .filter(|row| !due_only || row.state != checks::State::Ok)
                .collect();
            if args.flag("json") {
                // No free text for an agent but names, each with its terms hidden.
                let rows: Vec<Value> = rows
                    .iter()
                    .map(|row| redacted(row.json(show), &terms))
                    .collect();
                let report = json!({"checks": rows, "skipped": listing.skipped});
                return Some(done(format!("{report}\n")));
            }
            screen(&listing, &rows, show, due_only)
        }
        _ => return None,
    };
    said(done(line), &terms, Said::Lines)
}
