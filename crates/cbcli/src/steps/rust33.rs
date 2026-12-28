//! `day budget` (#170): save and show the monthly AI budget, from
//! `careerbrew_workday::budget`.
//!
//! It lives only here: the Python fallback runs this program. The amounts go
//! to the screen and the sealed store, never to an event.
use super::{recovery, said, Ctx, Said};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_workday::budget::{self, Outlook};
use chrono::{DateTime, FixedOffset, NaiveDate, TimeDelta, TimeZone};
use chrono_tz::Tz;
use serde_json::json;

/// The route keys this module serves.
pub const COMMANDS: &[&str] = &["day.budget"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-33",
    commands: COMMANDS,
    run,
};

/// A refusal never repeats what was typed: it may be an amount.
fn refused(message: &str) -> Outcome {
    recovery(&format!("{message} (breaks US-139)"))
}

/// When the tool read the usage: now, a date (its noon) or a full time.
fn when(given: Option<&str>, now: DateTime<Tz>) -> Option<DateTime<FixedOffset>> {
    let instant = now.fixed_offset();
    let Some(text) = given else {
        return Some(instant);
    };
    if let Ok(day) = text.parse::<NaiveDate>() {
        if day >= now.date_naive() {
            return (day == now.date_naive()).then_some(instant);
        }
        let noon = day.and_hms_opt(12, 0, 0)?;
        let noon = now.timezone().from_local_datetime(&noon).earliest()?;
        return Some(noon.fixed_offset());
    }
    let at = careerbrew_vault::clock::aware_at(text)?;
    (at <= instant + TimeDelta::minutes(5)).then_some(at)
}

/// Runs one of `COMMANDS`; None refuses (exit 64).
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "day.budget" {
        return None;
    }
    // A pin with no zone is in the settings zone, as `day start` reads it.
    let now = careerbrew_teacher::now_local(&ctx.root)
        .with_timezone(&careerbrew_tutor::local_zone(&ctx.root));
    let terms = ctx.say_terms()?;
    let given = [
        args.text("spent"),
        args.text("limit"),
        args.text("currency"),
    ];
    let mut text = String::new();
    match given {
        [None, None, None] if args.text("at").is_none() => {}
        [Some(spent), Some(limit), Some(code)] => {
            let (Some(spent), Some(limit), Some(currency)) = (
                budget::amount(spent),
                budget::amount(limit).filter(|limit| *limit > 0.0),
                budget::currency(code),
            ) else {
                return Some(refused(
                    "--spent and --limit take amounts such as 120.50 (the limit above zero), and --currency takes a code such as USD",
                ));
            };
            let Some(at) = when(args.text("at"), now) else {
                return Some(refused(
                    "--at takes a past date or time such as 2026-05-04 or 2026-05-04T09:00:00+00:00",
                ));
            };
            let point = budget::Point {
                at,
                spent,
                limit,
                currency,
            };
            if let Err(error) = budget::save(&ctx.root, point, now.fixed_offset()) {
                return Some(refused(&error.message));
            }
            text.push_str("saved the usage\n");
        }
        _ => {
            return Some(refused(
                "give --spent, --limit and --currency together, or none of them to see the budget",
            ))
        }
    }
    let points = match budget::points(&ctx.root) {
        Ok(points) => points,
        Err(error) => return Some(refused(&error.message)),
    };
    let outlook = budget::outlook(&points, now);
    if args.flag("json") {
        let (spent, limit, currency, projected) = match &outlook {
            Outlook::Known { point, projected } => (
                Some(point.spent),
                Some(point.limit),
                Some(point.currency.clone()),
                projected.ok(),
            ),
            Outlook::Unknown(_) => (None, None, None, None),
        };
        let report = json!({
            "line": outlook.line(now),
            "spent": spent,
            "limit": limit,
            "currency": currency,
            "projected": projected,
            "over": outlook.over(),
            "warning": outlook.warning(),
        });
        text = format!("{report}\n");
    } else if points.is_empty() {
        text.push_str(&format!(
            "AI budget: no usage saved yet: {}\n",
            budget::SAVE_HINT
        ));
    } else {
        for line in [Some(outlook.line(now)), outlook.warning()]
            .into_iter()
            .flatten()
        {
            text.push_str(&format!("{line}\n"));
        }
    }
    let done = Outcome {
        stdout: text,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    };
    if args.flag("json") {
        return Some(done); // Numbers and fixed words only.
    }
    said(done, &terms, Said::Lines)
}
