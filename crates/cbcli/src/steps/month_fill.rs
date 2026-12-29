//! `work proofs view monthly --month YYYY-MM --fill` (issues #6 and #8): the
//! draft of one month's row of a grading document. New in Rust. Before the
//! row it collects the month's merged pull requests, closed tickets and
//! threads. It changes no score and writes to no document.

use super::rust14::get;
use super::rust16::out;
use super::rust28b2_collect::Source;
use super::rust29b_connectors::{Conn, Ev};
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_career::month_row::{self, link, Month, Note, Sources, When};
use careerbrew_policy::outputs::cut;
use careerbrew_setup::value::from_canon;
use careerbrew_vault::canon::Canon;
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

/// The month's row from what is already saved: the evidence log and the lists
/// of the month an earlier `--fill` kept. It asks no source.
pub(super) fn saved_row(
    ctx: &Ctx,
    store: &Store,
    month: Month,
    when: When,
    records: &[Value],
    evidence: &[Value],
    zone: Tz,
) -> month_row::Row {
    let mut found = saved_items(evidence, zone);
    for (suffix, kind, at) in [
        ("", "pull request", "closedAt"),
        ("-tickets", "ticket", "at"),
    ] {
        let name = format!("work/proofs/months/{}{suffix}.json", month.name());
        let saved: Option<Value> = store
            .read_text(&ctx.root.join(name), None, false)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok());
        if let Some(list) = saved.as_ref().and_then(|saved| saved["sources"].as_array()) {
            found.extend(items(list, kind, at, zone));
        }
    }
    let notes = notes(evidence, month, zone);
    month_row::row(month, when, records, &notes, &sources_of(&found, month))
}

/// What the items say is finished, and whether any is of the month.
fn sources_of(items: &[Item], month: Month) -> Sources {
    Sources {
        done: items
            .iter()
            .filter(|item| item.kind != "thread")
            .map(|item| (item.url.clone(), item.day))
            .collect(),
        listed: items.iter().any(|item| month.holds(item.day)),
    }
}

/// The `gh` sources, and the errors of those that are not valid.
fn gh_sources(ctx: &Ctx, store: &Store) -> Option<(Vec<Source>, Vec<&'static str>)> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let items = super::rust28b2_collect::evidence_sources(&ctx.root, store, &plugins)?;
    let mut sources = Vec::new();
    let mut errors = Vec::new();
    for (origin, item) in &items {
        if !matches!(get(item, "kind"), Some(Canon::Str(kind)) if kind == "gh") {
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

/// The rows of one saved list of the month. The list of this local day is used
/// again; a fetch that fails leaves the saved list. A saved list answers only
/// for the question (`asked`) that made it.
fn month_list(
    store: &Store,
    path: &std::path::Path,
    asked: &[Value],
    now: DateTime<FixedOffset>,
    zone: Tz,
    errors: &mut Vec<&'static str>,
    fetch: impl FnOnce() -> (Vec<Value>, Vec<&'static str>),
) -> Option<Vec<Value>> {
    let saved: Option<Value> = store
        .read_text(path, None, false)
        .ok()?
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|saved: &Value| saved["asked"].as_array().map(Vec::as_slice) == Some(asked));
    let kept = saved.as_ref().and_then(|saved| saved["sources"].as_array());
    let fresh = saved
        .as_ref()
        .and_then(|saved| aware_at(saved["fetched_at"].as_str()?))
        .is_some_and(|at| {
            at.with_timezone(&zone).date_naive() == now.with_timezone(&zone).date_naive()
        });
    if let (true, true, Some(rows)) = (fresh, errors.is_empty(), kept) {
        return Some(rows.clone());
    }
    let (rows, failed) = fetch();
    errors.extend(failed);
    if !errors.is_empty() {
        return Some(kept.cloned().unwrap_or(rows));
    }
    // An empty answer is saved too, or a later outage brings old rows back.
    std::fs::create_dir_all(path.parent()?).ok()?;
    let text = json!({"fetched_at":now.to_rfc3339(),"asked":asked,"sources":rows}).to_string();
    store.write_text(path, &text).ok()?;
    Some(rows)
}

fn items(rows: &[Value], kind: &'static str, at: &str, zone: Tz) -> Vec<Item> {
    rows.iter()
        .filter_map(|row| Item::read(row, kind, at, zone))
        .collect()
}

/// The first day a list of the month asks for. From the month before: a proof
/// dated in this month may have merged then. The lists run up to today: a
/// later merge or close moves a claim to its own month.
fn list_start(month: Month) -> Option<NaiveDate> {
    month.first.checked_sub_months(Months::new(1))?.pred_opt()
}

/// The pull requests merged in the days of the month's list.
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
    let asked: Vec<Value> = sources
        .iter()
        .map(|source| json!([source.author, source.limit, source.host, "to today"]))
        .collect();
    let from = list_start(month)?;
    let to = now.date_naive().succ_opt()?;
    let rows = month_list(store, &path, &asked, now, zone, &mut errors, || {
        gh_items(&sources, from, to)
    })?;
    Some((items(&rows, "pull request", "closedAt", zone), errors))
}

/// A JQL filter without its `ORDER BY`, which cannot stand in brackets.
fn without_order(jql: &str) -> &str {
    let mut quote = None;
    let lower = jql.to_ascii_lowercase();
    for (at, c) in jql.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if lower[at..].starts_with("order by") => return jql[..at].trim(),
            None => {}
        }
    }
    jql.trim()
}

/// The source's own filter, or the connector's default one, for the tickets
/// resolved from `from` up to the day before `to`.
fn bounded_jql(own: Option<&str>, from: NaiveDate, to: NaiveDate) -> String {
    let days = format!("resolved >= \"{from}\" AND resolved < \"{to}\"");
    match own.map(without_order) {
        None => format!("assignee = currentUser() AND statusCategory = Done AND {days}"),
        Some("") => days,
        Some(filter) => format!("({filter}) AND {days}"),
    }
}

/// The jira sources of `work collect`, each with the jql of these days, and the
/// question a saved list answers. The days are not part of it: they move.
fn jira_sources(
    sources: &[(String, Canon)],
    from: NaiveDate,
    to: NaiveDate,
) -> (Vec<Canon>, Vec<Value>, Vec<&'static str>) {
    let mut ready = Vec::new();
    let mut asked = Vec::new();
    let mut errors = Vec::new();
    let policy = careerbrew_setup::plugins::effective_policy().ok();
    let allowed: Option<Vec<String>> = policy.as_ref().and_then(|policy| {
        let list = policy.get("allowed_connectors")?.as_array()?;
        Some(
            list.iter()
                .filter_map(|entry| entry.as_str().map(str::to_owned))
                .collect(),
        )
    });
    for (_, item) in sources {
        if !is_kind(item, "jira") {
            continue;
        }
        if policy.is_none()
            || super::rust28b2_collect::refusal("jira", allowed.as_deref()).is_some()
        {
            errors.push("closed tickets were not fetched: the plugin policy does not allow jira");
            continue;
        }
        let Canon::Map(pairs) = item else { continue };
        let own = match get(item, "jql") {
            None => None,
            Some(Canon::Str(jql)) => Some(jql.as_str()),
            Some(_) => {
                errors.push("a jira source is not valid (fix: `careerbrew config`)");
                continue;
            }
        };
        if super::rust29b_connectors::validate_settings("jira", item, false).is_err() {
            errors.push("a jira source is not valid (fix: `careerbrew config`)");
            continue;
        }
        let text = |key: &str| match get(item, key) {
            Some(Canon::Str(text)) => text.as_str(),
            _ => "",
        };
        // The person's own filter, whole: it may hold any text of the days.
        asked.push(json!([
            text("base_url"),
            text("email"),
            own.map(without_order)
        ]));
        let mut pairs: Vec<(Canon, Canon)> = pairs
            .iter()
            .filter(|(key, _)| !matches!(key, Canon::Str(key) if key == "jql"))
            .cloned()
            .collect();
        pairs.push((
            Canon::Str("jql".to_owned()),
            Canon::Str(bounded_jql(own, from, to)),
        ));
        ready.push(Canon::Map(pairs));
    }
    (ready, asked, errors)
}

/// The tickets each source closed. An error is a list that is not complete.
fn jira_items(ctx: &Ctx, sources: &[Canon]) -> (Vec<Value>, Vec<&'static str>) {
    let failed = "the closed tickets could not be fetched (fix: run `careerbrew connect jira`)";
    let (Some(mut conn), Some((terms, _))) = (Conn::new(&ctx.root), ctx.scan_terms()) else {
        return (Vec::new(), vec![failed]);
    };
    conn.terms = terms;
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for source in sources {
        // The reason may quote the company's address, so it is not printed.
        match conn.run(source, "jira", &mut false) {
            Ok(found) => rows.extend(found.iter().map(from_canon)),
            Err(_) => errors.push(failed),
        }
        if conn
            .events
            .drain(..)
            .any(|event| matches!(event, Ev::Cut(_)))
        {
            errors.push("the closed ticket list was cut short (fix: run `careerbrew connect jira` and retry the month)");
        }
    }
    (rows, errors)
}

fn is_kind(item: &Canon, kind: &str) -> bool {
    matches!(get(item, "kind"), Some(Canon::Str(found)) if found == kind)
}

/// The closed tickets of the month's list, when `proofs_fetch_tickets` is on.
/// Chat threads are named as not fetched: the Slack connector has one search
/// text and no dates.
fn tickets(
    ctx: &Ctx,
    store: &Store,
    month: Month,
    now: DateTime<FixedOffset>,
    zone: Tz,
) -> Option<(Vec<Item>, Vec<&'static str>)> {
    let settings = super::rust14::read_yaml(&ctx.root, "settings.yaml")?;
    if !matches!(
        get(&settings, "proofs_fetch_tickets"),
        Some(Canon::Bool(true))
    ) {
        return Some((Vec::new(), Vec::new()));
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    let sources = super::rust28b2_collect::evidence_sources(&ctx.root, store, &plugins)?;
    let (from, to) = (list_start(month)?, now.date_naive().succ_opt()?);
    let (ready, asked, mut errors) = jira_sources(&sources, from, to);
    let path = ctx
        .root
        .join(format!("work/proofs/months/{}-tickets.json", month.name()));
    let mut found = Vec::new();
    if !ready.is_empty() {
        let rows = month_list(store, &path, &asked, now, zone, &mut errors, || {
            jira_items(ctx, &ready)
        })?;
        found = items(&rows, "ticket", "at", zone);
    }
    if sources.iter().any(|(_, item)| is_kind(item, "slack")) {
        errors.push("chat threads were not fetched: the Slack connector cannot ask for one month");
    }
    Some((found, errors))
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
        let Some((closed, failed)) = tickets(ctx, store, month, now, zone) else {
            return Some(fail("the sources of the month cannot be read"));
        };
        items.extend(closed);
        errors.extend(failed);
    }
    let sources = sources_of(&items, month);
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
