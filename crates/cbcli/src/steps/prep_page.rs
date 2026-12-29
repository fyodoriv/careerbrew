//! Issue #6, piece A: one screen to prepare the next one-to-one, through
//! `work proofs list --prep`. It holds the manager's rating, the next meeting,
//! the proofs changed since the last one, the ladder gaps, priorities,
//! questions and the coverage of two months. New in Rust, so no recorded
//! Python answer exists.
//!
//! It writes only `work/one-to-one/prep-<day>.md` in the data folder, with
//! `prep-<day>.written.md`, the text the program wrote there. A later run keeps
//! every line of the page that is not in that text. The only source it reads is
//! the calendar. Nothing here writes a shared document.

use super::rust16::{out, pin_clock};
use super::Ctx;
use crate::Outcome;
use careerbrew_career::claim_check;
use careerbrew_career::claims::{self, Proof};
use careerbrew_career::month_row::{Month, When};
use careerbrew_day::loader::{self, DayPlan};
use careerbrew_day::meetings::{Calendar, CalendarRead, Fetch};
use careerbrew_policy::outputs::cut;
use careerbrew_setup::value::from_canon;
use careerbrew_vault::store::Store;
use chrono::{DateTime, Days, FixedOffset, Months, NaiveDate};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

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

const UNREAD: &str = "Calendar unread. The next one-to-one cannot be confirmed.";
const UNCONFIRMED: &str = "Unconfirmed one-to-one: ";

struct Meetings {
    /// The day of the last one-to-one that has ended.
    last: Option<NaiveDate>,
    /// The line about the next one.
    next: String,
    found: bool,
    /// The calendar is there and was read.
    read: bool,
}

fn meetings(
    ctx: &Ctx,
    store: &Store,
    now: DateTime<FixedOffset>,
    terms: &[String],
) -> Option<Meetings> {
    let today = now.date_naive();
    // The calendar counts the wall clock of the data folder's zone.
    let clock = now.naive_local().and_utc().timestamp_micros();
    let from = today.checked_sub_days(Days::new(BACK))?;
    let midnight = from.and_time(chrono::NaiveTime::MIN).and_utc();
    let mut plan = DayPlan::new(midnight.timestamp_micros());
    plan.days = (BACK + AHEAD) as i64;
    plan.remote_calendars = true;
    // Fetch Graph once for the whole window, then group meetings by local day.
    plan.calendar_read = CalendarRead::WatchPlan;
    plan.calendar_fetch = Fetch::Tolerant;
    let calendar: Option<Calendar> = loader::calendar(&ctx.root, store, &plan);
    let mut found = Meetings {
        last: None,
        next: String::new(),
        found: false,
        read: false,
    };
    let Some(calendar) = calendar else {
        found.next = UNREAD.into();
        return Some(found);
    };
    if !calendar.connected {
        found.next = "No calendar is connected (`careerbrew connect outlook`).".into();
        return Some(found);
    }
    found.read = calendar.errors.is_empty()
        && (number(from)..number(today) + AHEAD as i64)
            .all(|day| calendar.errors_on(day).is_empty());
    // A meeting that runs now has not ended.
    let on = |day: NaiveDate, ended: bool| {
        calendar
            .day(number(day))
            .iter()
            .find(|event| one_to_one(&event.title) && (event.end <= clock) == ended)
    };
    found.last = (0..=BACK)
        .filter_map(|back| today.checked_sub_days(Days::new(back)))
        .find(|day| on(*day, true).is_some());
    let next = (0..AHEAD)
        .filter_map(|ahead| today.checked_add_days(Days::new(ahead)))
        .find_map(|day| on(day, false));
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
        None if !found.read => UNREAD.into(),
        None => format!("No one-to-one is on the calendar in the next {AHEAD} days."),
    };
    if !found.read && found.found {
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
    unread: bool,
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
        meetings(ctx, store, now, terms).ok_or("could not tell the days of the calendar")?;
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

    let tasks = careerbrew_career::ranking::open_rows(&ctx.root, now);
    let mut lines: Vec<String> = tasks
        .iter()
        .flatten()
        .filter_map(|task| task["title"].as_str())
        .take(PRIORITIES)
        .enumerate()
        .map(|(at, title)| format!("{}. {}", at + 1, cut(title, LINE, terms)))
        .collect();
    let priorities = lines.len();
    if priorities == 0 {
        missing.push("tasks");
        let line = if tasks.is_some() {
            "No open task to propose (`careerbrew work task \"<title>\"`)."
        } else {
            "The open tasks cannot be read (`careerbrew data show work/tasks.yaml --keys`)."
        };
        lines.push(line.into());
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
        unread: calendar.next == UNREAD,
    })
}

/// The new page, with every line of the old one that is not in `written`,
/// the text the program wrote last. Such a line stays in its section.
fn keep_own(old: &str, written: &str, new: &str) -> String {
    let mut program: HashMap<&str, usize> = HashMap::new();
    for line in written.lines() {
        *program.entry(line).or_default() += 1;
    }
    let mut section = 0;
    let mut own = Vec::new();
    for line in old.lines() {
        match program.get_mut(line).filter(|left| **left > 0) {
            Some(left) => {
                *left -= 1;
                if line.starts_with("## ") {
                    section += 1;
                }
            }
            None => own.push((section, line)),
        }
    }
    let mut page: Vec<&str> = new.lines().collect();
    let starts: Vec<usize> = (0..page.len())
        .filter(|at| page[*at].starts_with("## "))
        .collect();
    // From the end, so that the earlier places stay where they are.
    for section in (0..=starts.len()).rev() {
        let mut end = starts.get(section).copied().unwrap_or(page.len());
        while end > 0 && page[end - 1].is_empty() {
            end -= 1;
        }
        let lines = own
            .iter()
            .filter(|(at, _)| (*at).min(starts.len()) == section)
            .map(|(_, line)| *line);
        page.splice(end..end, lines);
    }
    page.join("\n") + "\n"
}

/// Save the page of the day; the text that is on it now.
fn save(store: &Store, path: &Path, record: &Path, text: &str) -> Result<String, &'static str> {
    let read = |path: &Path| {
        store
            .read_text(path, None, false)
            .map_err(|_| "the prep page of today cannot be read")
    };
    let page = match read(path)? {
        Some(old) => keep_own(&old, read(record)?.as_deref().unwrap_or(text), text),
        None => text.to_owned(),
    };
    store
        .write_text(path, &page)
        .and_then(|()| store.write_text(record, text))
        .map_err(|_| "could not save the prep page")?;
    Ok(page)
}

/// `work proofs list --prep`. None refuses a clock this reader cannot use.
pub(super) fn run(ctx: &Ctx, store: &Store, visible: bool, terms: &[String]) -> Option<Outcome> {
    if !super::one_to_one::on(&ctx.root, SETTING) {
        return Some(fail(
            "this step is off; turn it on with `careerbrew config set one_to_one_prep true`",
        ));
    }
    pin_clock(&ctx.root)?;
    // A pinned clock keeps its own offset, so move it to the folder's zone.
    let now = careerbrew_teacher::now_local(&ctx.root)
        .with_timezone(&careerbrew_tutor::local_zone(&ctx.root))
        .fixed_offset();
    let mut page = match build(ctx, store, now, terms) {
        Ok(page) => page,
        Err(why) => return Some(fail(why)),
    };
    let day = now.date_naive();
    let relative = format!("work/one-to-one/prep-{day}.md");
    let path = ctx.root.join(&relative);
    let record = path.with_extension("written.md");
    if std::fs::create_dir_all(ctx.root.join("work/one-to-one")).is_err() {
        return Some(fail("could not save the prep page"));
    }
    let locked = careerbrew_vault::lock::with_lock(&path, || {
        if page.unread {
            // Only reuse the generated line from today's record, never a personal edit.
            let previous = store
                .read_text(&record, None, false)
                .map_err(|_| "the prep page of today cannot be read")?;
            if let Some(next) = previous.as_deref().and_then(|text| {
                text.lines().find_map(|line| {
                    line.strip_prefix("Next one-to-one: ")
                        .or_else(|| line.strip_prefix(UNCONFIRMED))
                })
            }) {
                let next = careerbrew_policy::outputs::redact_union(next, terms);
                let line = format!("{UNREAD}\n{UNCONFIRMED}{next}");
                page.text = page.text.replacen(UNREAD, &line, 1);
            }
        }
        save(store, &path, &record, &page.text)
    });
    let text = match locked.unwrap_or(Err("could not lock the prep page")) {
        Ok(text) => text,
        Err(why) => return Some(fail(why)),
    };
    {
        use super::rust10::work::{emit, quote};
        let fields = [("action", quote("prep")), ("status", quote("ok"))];
        emit(ctx, "work.proofs", &fields);
    }
    if visible {
        return Some(out(format!("{text}\nsaved: {relative}\n"), 0));
    }
    let missing = if page.missing.is_empty() {
        "none".to_owned()
    } else {
        page.missing.join(", ")
    };
    let found = if page.unread {
        "unconfirmed"
    } else if page.found {
        "found"
    } else {
        "not found"
    };
    Some(out(
        format!(
            "prep page {relative}: {} changes, {} gaps, {} priorities, {} questions, {} of 2 months uncovered, next one-to-one: {found}, missing sources: {missing} (the page prints only in your own terminal)\n",
            page.changes, page.gaps, page.priorities, page.questions, page.uncovered,
        ),
        0,
    ))
}
