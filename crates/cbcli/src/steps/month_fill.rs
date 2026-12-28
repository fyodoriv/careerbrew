//! `work proofs view monthly --month YYYY-MM --fill` (issues #6 and #8): the
//! draft of one month's row of a grading document. New in Rust. Before the
//! row it collects the month's merged pull requests, closed tickets and
//! threads. It changes no score and writes to no document.

use super::rust16::out;
use super::rust28b2_collect::Source;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_career::month_row::{self, link, Month, Note, Sources, When};
use careerbrew_policy::outputs::cut;
use careerbrew_setup::value::from_canon;
use careerbrew_vault::clock::aware_at;
use careerbrew_vault::store::Store;
use chrono::{DateTime, FixedOffset, Months, NaiveDate};
use chrono_tz::Tz;
use serde_json::{json, Value};
use std::process::{Command, Stdio};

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

/// The day of a stamp in the user's zone as it was at that time: an ISO time,
/// Jira's `+0000` too, or a date.
fn local_day(text: &str, zone: Tz) -> Option<NaiveDate> {
    aware_at(text)
        .map(|at| at.with_timezone(&zone).date_naive())
        .or_else(|| text.parse().ok())
}

/// The user's own notes of the month.
fn notes(evidence: &[Value], month: Month, zone: Tz) -> Vec<Note> {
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

/// One merged pull request, closed ticket or thread.
struct Item {
    kind: &'static str,
    title: String,
    url: String,
    day: NaiveDate,
}

impl Item {
    fn read(row: &Value, kind: &'static str, at: &str, zone: Tz) -> Option<Self> {
        Some(Self {
            kind,
            title: row["title"].as_str().unwrap_or("").to_owned(),
            url: link(row["url"].as_str().filter(|url| !url.is_empty())?),
            day: local_day(row[at].as_str()?, zone)?,
        })
    }
}

/// The closed tickets, merged pull requests and threads `work collect` saved.
fn saved_items(evidence: &[Value], zone: Tz) -> Vec<Item> {
    evidence
        .iter()
        .filter_map(|row| match row["kind"].as_str()? {
            "jira" => Item::read(row, "ticket", "at", zone),
            "github" => Item::read(row, "pull request", "merged_at", zone),
            "slack" => Item::read(row, "thread", "at", zone),
            _ => None,
        })
        .collect()
}

/// The `gh` sources, and the errors of those that are not valid.
fn gh_sources(ctx: &Ctx, store: &Store) -> Option<(Vec<Source>, Vec<&'static str>)> {
    use super::rust14::get;
    let plugins = careerbrew_setup::redaction::installed()?;
    let items = super::rust28b2_collect::evidence_sources(&ctx.root, store, &plugins)?;
    let mut sources = Vec::new();
    let mut errors = Vec::new();
    for (origin, item) in &items {
        if !matches!(get(item, "kind"), Some(careerbrew_vault::canon::Canon::Str(kind)) if kind == "gh")
        {
            continue;
        }
        match super::rust28b2_collect::source(item, origin) {
            Some(source) => sources.push(source),
            None => errors.push("a gh source is not valid (fix: `careerbrew config`)"),
        }
    }
    Some((sources, errors))
}

/// The pull requests each source merged in these days. An error is a list
/// that is not complete.
fn gh_items(sources: &[Source], from: NaiveDate, to: NaiveDate) -> (Vec<Value>, Vec<&'static str>) {
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for source in sources {
        let mut command = Command::new("gh");
        command
            .args(["search", "prs", "--author", &source.author])
            .args(["--merged-at", &format!("{from}..{to}")])
            .args(["--limit", &source.limit, "--json", "title,url,closedAt"])
            .stdin(Stdio::null());
        if let Some(host) = &source.host {
            command.env("GH_HOST", host);
        }
        let list = command
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| serde_json::from_slice::<Vec<Value>>(&out.stdout).ok());
        let Some(list) = list else {
            errors.push("a pull request list could not be fetched (fix: run `gh auth status`)");
            continue;
        };
        if source.limit.parse() == Ok(list.len()) {
            errors.push("a pull request list reached its `limit` and may be cut off");
        }
        rows.extend(list);
    }
    (rows, errors)
}

/// The pull requests merged from the month before up to today. The list of
/// this local day is used again; a fetch that fails leaves the saved list.
fn merged(
    ctx: &Ctx,
    store: &Store,
    month: Month,
    now: DateTime<FixedOffset>,
    zone: Tz,
) -> Option<(Vec<Item>, Vec<&'static str>)> {
    let path = ctx
        .root
        .join(format!("work/proofs/months/{}.json", month.name()));
    let (sources, mut errors) = gh_sources(ctx, store)?;
    // A saved list answers only for the sources and the days that made it.
    let asked: Vec<Value> = sources
        .iter()
        .map(|source| json!([source.author, source.limit, source.host, "to today"]))
        .collect();
    let saved: Option<Value> = store
        .read_text(&path, None, false)
        .ok()?
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|saved: &Value| saved["asked"].as_array() == Some(&asked));
    let items = |rows: &[Value]| {
        rows.iter()
            .filter_map(|row| Item::read(row, "pull request", "closedAt", zone))
            .collect::<Vec<_>>()
    };
    let kept = saved.as_ref().and_then(|saved| saved["sources"].as_array());
    let fresh = saved
        .as_ref()
        .and_then(|saved| aware_at(saved["fetched_at"].as_str()?))
        .is_some_and(|at| {
            at.with_timezone(&zone).date_naive() == now.with_timezone(&zone).date_naive()
        });
    if let (true, true, Some(rows)) = (fresh, errors.is_empty(), kept) {
        return Some((items(rows), errors));
    }
    // From the month before: a proof dated in this month may have merged then.
    // Up to today: a later merge moves a claim to its own month.
    let from = month.first.checked_sub_months(Months::new(1))?.pred_opt()?;
    let (rows, failed) = gh_items(&sources, from, now.date_naive().succ_opt()?);
    errors.extend(failed);
    if !errors.is_empty() {
        let rows = kept.map_or(rows.as_slice(), Vec::as_slice);
        return Some((items(rows), errors));
    }
    if !rows.is_empty() {
        std::fs::create_dir_all(path.parent()?).ok()?;
        let text = json!({"fetched_at":now.to_rfc3339(),"asked":asked,"sources":rows}).to_string();
        store.write_text(&path, &text).ok()?;
    }
    Some((items(&rows), errors))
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
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let notes = notes(&evidence, month, zone);
    let mut items = saved_items(&evidence, zone);
    let mut errors = Vec::new();
    if when != When::Next {
        let Some((pulls, failed)) = merged(ctx, store, month, now, zone) else {
            return Some(fail("the sources of the month cannot be read"));
        };
        items.extend(pulls);
        errors = failed;
    }
    let sources = Sources {
        done: items
            .iter()
            .filter(|item| item.kind != "thread")
            .map(|item| (item.url.clone(), item.day))
            .collect(),
        listed: items.iter().any(|item| month.holds(item.day)),
    };
    let row = month_row::row(month, when, &records, &notes, &sources);
    // Collected work of the month that no line of the row has.
    let mut seen = row.links.clone();
    let rest: Vec<&Item> = items
        .iter()
        .filter(|item| month.holds(item.day) && seen.insert(item.url.clone()))
        .collect();
    event(ctx);
    let mut text = String::new();
    let mut listed = Vec::new();
    if show {
        text = crate::say(row.text, terms)?;
        for item in &rest {
            let title = cut(&item.title, 200, terms);
            listed.push(json!({"kind":item.kind,"title":title,"url":item.url}));
        }
    }
    if args.flag("json") {
        let data = json!({
            "month": month.name(),
            "coverage": {"sourced": row.sourced, "claims": row.claims},
            "covered": row.covered,
            "row": text,
            "not_judged": rest.len(),
            "collected": listed,
            "errors": errors,
        });
        return Some(out(format!("{data}\n"), 0));
    }
    if !show {
        let source = if row.covered {
            ""
        } else {
            ", no source for this month"
        };
        text = format!(
            "month {}: {} of {} claims sourced, {} collected items not judged{source} (the row prints only in your own terminal or the web app)\n",
            month.name(),
            row.sourced,
            row.claims,
            rest.len(),
        );
    }
    if !listed.is_empty() {
        text.push_str("\nCollected, not judged (not part of the row):\n");
        for item in &listed {
            let field = |name: &str| item[name].as_str().unwrap_or("").to_owned();
            let (kind, title, url) = (field("kind"), field("title"), field("url"));
            text.push_str(&format!("- {kind}: {title}, {url}\n"));
        }
    }
    for error in errors {
        text.push_str(&format!("warning: {error}\n"));
    }
    Some(out(text, 0))
}
