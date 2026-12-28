//! Issue #6, piece A: one screen to prepare the next one-to-one, through
//! `work proofs list --prep`. It holds the manager's rating, the next meeting,
//! the proofs changed since the last one, the ladder gaps, priorities,
//! questions and the coverage of two months. New in Rust, so no recorded
//! Python answer exists.
//!
//! It writes only `work/one-to-one/prep-<day>.md` in the data folder and reads
//! no source but the calendar. Nothing here writes a shared document.

use super::rust16::{out, pin_clock};
use super::Ctx;
use crate::Outcome;
use careerbrew_career::claim_check;
use careerbrew_career::claims::{self, Proof};
use careerbrew_career::month_row::{Month, When};
use careerbrew_day::loader::{self, DayPlan};
use careerbrew_day::meetings::{Calendar, Fetch};
use careerbrew_policy::outputs::cut;
use careerbrew_setup::value::from_canon;
use careerbrew_vault::store::Store;
use chrono::{DateTime, Days, FixedOffset, Months, NaiveDate};
use serde_json::Value;

const SETTING: &str = "one_to_one_prep";
/// Calendar days read before and from today.
const BACK: u64 = 35;
const AHEAD: u64 = 28;
/// How far back changes are listed when no earlier meeting is found.
const NO_MEETING: u64 = 14;
const CHANGES: usize = 8;
const GAPS: usize = 3;
const PRIORITIES: usize = 5;
const QUESTIONS: usize = 5;
const LINE: usize = 140;
/// Words of an event title that name a one-to-one.
const NAMES: [&str; 8] = [
    "1:1",
    "1-1",
    "1on1",
    "1-on-1",
    "1 on 1",
    "one-on-one",
    "one on one",
    "one-to-one",
];

fn fail(message: &str) -> Outcome {
    out(format!("error: {message} (breaks US-129)\n"), 2)
}

fn one_to_one(title: &str) -> bool {
    let title = title.to_lowercase();
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    NAMES.iter().any(|name| {
        title.match_indices(name).any(|(at, _)| {
            !word(title[..at].chars().next_back()) && !word(title[at + name.len()..].chars().next())
        })
    })
}

/// Days since 1970-01-01, as the calendar counts them.
fn number(day: NaiveDate) -> i64 {
    (day - NaiveDate::default()).num_days()
}

struct Meetings {
    /// The day of the last one-to-one before today.
    last: Option<NaiveDate>,
    /// The line about the next one.
    next: String,
    found: bool,
    /// The calendar is there and was read.
    read: bool,
}

fn meetings(ctx: &Ctx, store: &Store, today: NaiveDate, terms: &[String]) -> Option<Meetings> {
    let from = today.checked_sub_days(Days::new(BACK))?;
    let midnight = from.and_time(chrono::NaiveTime::MIN).and_utc();
    let mut plan = DayPlan::new(midnight.timestamp_micros());
    plan.days = (BACK + AHEAD) as i64;
    plan.remote_calendars = true;
    plan.calendar_fetch = Fetch::Tolerant;
    let calendar: Option<Calendar> = loader::calendar(&ctx.root, store, &plan);
    let mut found = Meetings {
        last: None,
        next: String::new(),
        found: false,
        read: false,
    };
    let Some(calendar) = calendar else {
        found.next = "The calendar cannot be read (`careerbrew config`).".into();
        return Some(found);
    };
    if !calendar.connected {
        found.next = "No calendar is connected (`careerbrew setup`).".into();
        return Some(found);
    }
    found.read = calendar.errors.is_empty();
    let on = |day: NaiveDate| {
        calendar
            .day(number(day))
            .iter()
            .find(|event| one_to_one(&event.title))
    };
    found.last = (1..=BACK)
        .filter_map(|back| today.checked_sub_days(Days::new(back)))
        .find(|day| on(*day).is_some());
    let next = (0..AHEAD)
        .filter_map(|ahead| today.checked_add_days(Days::new(ahead)))
        .find_map(on);
    found.next = match next {
        Some(event) => {
            found.found = true;
            let at = event.start_text.get(..16).unwrap_or(&event.start_text);
            format!(
                "Next one-to-one: {}, {}",
                at.replace('T', " "),
                cut(&event.title, LINE, terms)
            )
        }
        None => format!("No one-to-one is on the calendar in the next {AHEAD} days."),
    };
    if !found.read {
        found
            .next
            .push_str(" A calendar source was not read, so a meeting may be missing.");
    }
    Some(found)
}

/// The judged proofs whose work ends on or after `since`, newest first.
fn changed(records: &[Value], proofs: &[Proof], since: NaiveDate, terms: &[String]) -> Vec<String> {
    let mut found: Vec<(&str, String)> = records
        .iter()
        .filter(|row| row["verdict"] == "pass")
        .filter(|row| matches!(row["retired"], Value::Null | Value::Bool(false)))
        .filter_map(|row| {
            let end = row["end"].as_str().or_else(|| row["date"].as_str())?;
            if end.parse::<NaiveDate>().ok()? < since {
                return None;
            }
            let claim = cut(row["claim"].as_str()?, LINE, terms);
            let url = row["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|source| source["url"].as_str())
                .chain(row["url"].as_str())
                .find(|url| !url.is_empty());
            let line = match url {
                Some(url) => format!("- {claim}, {url} {}", claims::label(proofs, url)),
                None => format!("- {claim} (self-reported)"),
            };
            Some((end, line))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, line)| line).collect()
}

struct Page {
    text: String,
    missing: Vec<&'static str>,
    changes: usize,
    gaps: usize,
    priorities: usize,
    questions: usize,
    uncovered: usize,
    found: bool,
}

fn section(text: &mut String, title: &str, lines: &[String]) {
    text.push_str(&format!("\n## {title}\n{}\n", lines.join("\n")));
}

fn build(
    ctx: &Ctx,
    store: &Store,
    now: DateTime<FixedOffset>,
    terms: &[String],
) -> Result<Page, &'static str> {
    let today = now.date_naive();
    let mut missing = Vec::new();
    let read = |name: &str| -> Result<Vec<Value>, ()> {
        let rows = store
            .read_jsonl(&ctx.root.join(name), false)
            .map_err(drop)?;
        Ok(rows.iter().map(from_canon).collect())
    };
    let records =
        read("work/proofs/records.jsonl").map_err(|()| "the proof store cannot be read")?;
    let evidence = read("work/evidence.jsonl")
        .map_err(|()| "the evidence log work/evidence.jsonl cannot be read")?;

    let mut head = format!("# One-to-one prep, {today}\n\n");
    let rating = claim_check::rating(store, &ctx.root);
    match &rating {
        Ok(Some(_)) => (),
        Ok(None) => {
            missing.push("rating");
            head.push_str(
                "> No manager rating is saved (save it with `careerbrew work proofs save`).\n\n",
            );
        }
        Err(_) => missing.push("rating"),
    }
    let calendar =
        meetings(ctx, store, today, terms).ok_or("could not tell the days of the calendar")?;
    if !calendar.read {
        missing.push("calendar");
    }
    head.push_str(&format!("{}\n", calendar.next));
    let mut text = claim_check::with_rating(store, &ctx.root, head);

    let since = calendar
        .last
        .or_else(|| today.checked_sub_days(Days::new(NO_MEETING)))
        .ok_or("could not tell the day of the last one-to-one")?;
    let mut lines = changed(&records, &claims::judged(&records), since, terms);
    let changes = lines.len();
    if changes == 0 {
        lines.push("No judged proof changed (`careerbrew work proofs list`).".into());
    } else if changes > CHANGES {
        lines.truncate(CHANGES);
        lines.push(format!("- and {} more", changes - CHANGES));
    }
    if calendar.last.is_none() {
        lines.insert(
            0,
            format!("No earlier one-to-one was found: these are the last {NO_MEETING} days."),
        );
    }
    section(&mut text, &format!("Changed since {since}"), &lines);

    let assessed = careerbrew_career::ladder_grade::target()
        .and_then(|(ladder, level)| careerbrew_career::promo::assess(&ladder, &level, &now));
    let (title, lines, gap_names) = match assessed {
        Ok(assessment) => {
            let gaps: Vec<_> = careerbrew_career::promo::gaps(&assessment)
                .into_iter()
                .take(GAPS)
                .collect();
            let lines: Vec<String> = gaps
                .iter()
                .map(|gap| {
                    let how = cut(&gap.how_to_close, LINE, terms);
                    format!("- {}: {how}", gap.name)
                })
                .collect();
            let title = format!(
                "Gaps to {} (ladder {})",
                assessment.level, assessment.ladder
            );
            let names: Vec<String> = gaps.into_iter().map(|gap| gap.name).collect();
            (title, lines, names)
        }
        Err(_) => {
            missing.push("ladder");
            let line = "The ladder cannot be read (`careerbrew work gaps` says why).";
            ("Gaps".to_owned(), vec![line.to_owned()], Vec::new())
        }
    };
    let gaps = gap_names.len();
    let none = lines.is_empty();
    section(
        &mut text,
        &title,
        &if none {
            vec!["No gap on this ladder level.".to_owned()]
        } else {
            lines
        },
    );

    let tasks = careerbrew_career::ranking::open_rows(&ctx.root, now).unwrap_or_default();
    let mut lines: Vec<String> = tasks
        .iter()
        .filter_map(|task| task["title"].as_str())
        .take(PRIORITIES)
        .enumerate()
        .map(|(at, title)| format!("{}. {}", at + 1, cut(title, LINE, terms)))
        .collect();
    let priorities = lines.len();
    if priorities == 0 {
        missing.push("tasks");
        lines.push("No open task to propose (`careerbrew work add`).".into());
    }
    section(&mut text, "Proposed priorities", &lines);

    let mut questions = Vec::new();
    match rating {
        Ok(Some(rating)) => questions.extend(
            rating
                .areas
                .iter()
                .filter(|(_, level)| *level == "below")
                .map(|(area, _)| format!("- What would move {area} to meets?")),
        ),
        _ => questions.push("- What is my rating now, and what would raise it?".to_owned()),
    }
    questions.extend(
        gap_names
            .iter()
            .take(2)
            .map(|name| format!("- Which work would count for {name}?")),
    );
    questions.push("- Do these priorities match yours? What would you drop?".to_owned());
    questions.truncate(QUESTIONS);
    section(&mut text, "Questions", &questions);

    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let mut uncovered = 0;
    let mut lines = Vec::new();
    let months = [today.checked_sub_months(Months::new(1)), Some(today)];
    for day in months.into_iter().flatten() {
        let month = Month::parse(&day.format("%Y-%m").to_string()).ok_or("not a month")?;
        let when = When::of(month, today).ok_or("not a month")?;
        let row = super::month_fill::saved_row(ctx, store, month, when, &records, &evidence, zone);
        let state = if row.covered {
            ""
        } else {
            uncovered += 1;
            ", uncovered: no source for this month"
        };
        lines.push(format!(
            "- {}: {} of {} claims sourced{state}",
            month.name(),
            row.sourced,
            row.claims
        ));
    }
    section(&mut text, "Coverage per month", &lines);

    Ok(Page {
        text,
        missing,
        changes,
        gaps,
        priorities,
        questions: questions.len(),
        uncovered,
        found: calendar.found,
    })
}

/// `work proofs list --prep`. None refuses a clock this reader cannot use.
pub(super) fn run(ctx: &Ctx, store: &Store, visible: bool, terms: &[String]) -> Option<Outcome> {
    if !super::one_to_one::on(&ctx.root, SETTING) {
        return Some(fail(
            "this step is off; turn it on with `careerbrew config set one_to_one_prep true`",
        ));
    }
    pin_clock(&ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root);
    let page = match build(ctx, store, now, terms) {
        Ok(page) => page,
        Err(why) => return Some(fail(why)),
    };
    let relative = format!("work/one-to-one/prep-{}.md", now.date_naive());
    let path = ctx.root.join(&relative);
    let saved = std::fs::create_dir_all(ctx.root.join("work/one-to-one")).is_ok()
        && store.write_text(&path, &page.text).is_ok();
    if !saved {
        return Some(fail("could not save the prep page"));
    }
    {
        use super::rust10::work::{emit, quote};
        let fields = [("action", quote("prep")), ("status", quote("ok"))];
        emit(ctx, "work.proofs", &fields);
    }
    if visible {
        return Some(out(format!("{}\nsaved: {relative}\n", page.text), 0));
    }
    let missing = if page.missing.is_empty() {
        "none".to_owned()
    } else {
        page.missing.join(", ")
    };
    let found = if page.found { "found" } else { "not found" };
    Some(out(
        format!(
            "prep page {relative}: {} changes, {} gaps, {} priorities, {} questions, {} of 2 months uncovered, next one-to-one: {found}, missing sources: {missing} (the page prints only in your own terminal)\n",
            page.changes, page.gaps, page.priorities, page.questions, page.uncovered,
        ),
        0,
    ))
}
