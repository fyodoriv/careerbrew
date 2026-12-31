//! Run pages for the day commands, as `report.render`, `report.summary` and
//! `report.write` make them. Tables and logs are not needed here.

use careerbrew_vault::atomic::write_bytes;
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

const CSS: &str = include_str!("page.css");
/// `report.KEEP_PER_RUN`.
const KEEP_PER_RUN: usize = 20;

/// One `report.Item`. `detail` goes into the page only.
#[derive(Default)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub evidence: String,
    pub why: String,
    pub command: String,
    pub detail: String,
}

/// One `report.Run` of a personal page with careerbrew's own verdict.
#[derive(Default)]
pub struct Run {
    pub run: &'static str,
    pub title: String,
    pub headline: String,
    pub counts: Vec<(&'static str, i64)>,
    pub done: Vec<Item>,
    pub blockers: Vec<Item>,
    pub next: Vec<Item>,
    pub commands: Vec<String>,
}

/// What `report.finish` prints and logs about a written page.
pub struct Written {
    pub page: PathBuf,
    /// `report.summary_line`.
    pub line: String,
    pub status: &'static str,
}

impl Run {
    pub fn status(&self) -> &'static str {
        if self.blockers.is_empty() {
            "ok"
        } else {
            "blocked"
        }
    }

    /// `report.summary_line`.
    pub fn summary_line(&self) -> String {
        let first = self
            .next
            .first()
            .filter(|item| !item.command.is_empty())
            .map(|item| format!("; next: {}", item.command))
            .unwrap_or_default();
        let head = if self.headline.is_empty() {
            String::new()
        } else {
            format!("{}; ", self.headline)
        };
        format!(
            "{}: {}: {head}{} done, {} blocker(s), {} next action(s){first}",
            self.run,
            self.status(),
            self.done.len(),
            self.blockers.len(),
            self.next.len()
        )
    }
}

/// `html.escape(text)`.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// `report._words`: each ISO day that no `T` or digit follows reads as words.
fn words(text: &str) -> String {
    let bytes = text.as_bytes();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut copied = 0;
    let mut at = 0;
    while at + 10 <= bytes.len() {
        let day = text
            .get(at..at + 10)
            .filter(|part| {
                part.bytes().enumerate().all(|(n, b)| match n {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                })
            })
            .filter(|_| !text[..at].chars().next_back().is_some_and(word))
            .filter(|_| !text[at + 10..].chars().next().is_some_and(word));
        match day.and_then(|part| NaiveDate::parse_from_str(part, "%Y-%m-%d").ok()) {
            Some(date) => {
                out.push_str(&text[copied..at]);
                out.push_str(&date.format("%a %b %-d").to_string());
                at += 10;
                copied = at;
            }
            None => at += 1,
        }
    }
    out.push_str(&text[copied..]);
    out
}

fn item_html(item: &Item, kind: &str) -> String {
    let mut out = format!("<li>{}", esc(&item.label));
    if !item.detail.is_empty() {
        out.push_str(&format!(
            "<div class=\"detail\">{}</div>",
            esc(&item.detail)
        ));
    }
    if !item.evidence.is_empty() {
        out.push_str(&format!(
            "<div class=\"muted small\">{}</div>",
            esc(&item.evidence)
        ));
    }
    if !item.why.is_empty() {
        out.push_str(&format!(
            "<div><span class=\"muted\">Why:</span> {}</div>",
            esc(&item.why)
        ));
    }
    if !item.command.is_empty() {
        let label = match kind {
            "done" => "Ran",
            "blockers" => "Fix",
            _ => "Run",
        };
        out.push_str(&format!(
            "<div class=\"fix\"><b>{label}:</b> <code>{}</code></div>",
            esc(&item.command)
        ));
    }
    out.push_str("</li>");
    out
}

fn section(title: &str, kind: &str, items: &[Item], empty: &str) -> String {
    let tag = if kind == "next" { "ol" } else { "ul" };
    let body = if items.is_empty() {
        format!("<p class=\"empty\">{}</p>", esc(empty))
    } else {
        let inner: String = items.iter().map(|item| item_html(item, kind)).collect();
        format!("<{tag} class=\"items\">{inner}</{tag}>")
    };
    format!(
        "<section class=\"{kind}\" aria-labelledby=\"h-{kind}\"><h2 id=\"h-{kind}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        esc(title),
        items.len()
    )
}

/// `report.render`.
fn render(
    run: &Run,
    at: &DateTime<FixedOffset>,
    id: &str,
    version: &str,
    drafts: &[Value],
) -> String {
    let verdict = if run.blockers.is_empty() {
        "OK: nothing blocks"
    } else {
        "Blocked: fix the blockers first"
    };
    let kpis: String = run
        .counts
        .iter()
        .map(|(key, n)| format!("<li><b>{n}</b>{}</li>", esc(&key.replace('_', " "))))
        .collect();
    let commands: String = run
        .commands
        .iter()
        .map(|c| format!("<li><code>{}</code></li>", esc(c)))
        .collect();
    let title = esc(&words(&run.title));
    let mut out = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><style>{CSS}</style></head><body><main><h1>{title}</h1><p class=\"muted small\">{} \u{b7} run <code>{}</code></p>",
        esc(&at.format("%a %b %-d, %H:%M").to_string()),
        esc(id)
    );
    out.push_str(&format!(
        "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>",
        run.status()
    ));
    if !run.headline.is_empty() {
        out.push_str(&format!(
            "<p class=\"headline\">{}</p>",
            esc(&words(&run.headline))
        ));
    }
    out.push_str(&format!(
        "<p class=\"small jump\"><a href=\"#h-blockers\">Blockers ({})</a> \u{b7} <a href=\"#h-next\">Next ({})</a> \u{b7} <a href=\"#h-done\">Done ({})</a></p>",
        run.blockers.len(),
        run.next.len(),
        run.done.len()
    ));
    if !kpis.is_empty() {
        out.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    }
    if !drafts.is_empty() {
        out.push_str("<section aria-labelledby=\"h-drafts\" style=\"overflow-wrap:anywhere\"><h2 id=\"h-drafts\">Drafts waiting for you</h2><ul class=\"items\">");
        for row in drafts {
            if let Some(warning) = row["warning"].as_str() {
                out.push_str(&format!("<li>{}</li>", esc(warning)));
                continue;
            }
            let show = |key: &str| esc(row[key].as_str().unwrap_or_default());
            let mut who = show("recipient");
            let url = show("url");
            if url.starts_with("https://") {
                who = format!("<a href=\"{url}\" target=\"_blank\" rel=\"noreferrer\">{who}</a>");
            }
            out.push_str(&format!(
                "<li>{who}<div>{}</div><div class=\"small muted\">{} ago · {}</div></li>",
                show("topic"),
                show("age"),
                show("status")
            ));
        }
        out.push_str("</ul></section>");
    }
    out.push_str(&section(
        "Blockers",
        "blockers",
        &run.blockers,
        "No blockers.",
    ));
    out.push_str(&section("Next", "next", &run.next, "Nothing to do next."));
    out.push_str(&section(
        "Done",
        "done",
        &run.done,
        "Nothing finished in this run.",
    ));
    if !commands.is_empty() {
        out.push_str(&format!("<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\">{commands}</ul></section>"));
    }
    out.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer></main></body></html>",
        esc(version)
    ));
    out
}

/// `json.dumps(value, indent=1, sort_keys=True)` for a value whose keys are
/// already in order.
fn dumps(value: &Value) -> Option<String> {
    let mut bytes = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
    serde::Serialize::serialize(value, &mut serializer).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() && c != '\u{7f}' {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    Some(out)
}

fn object(pairs: Vec<(&str, Value)>) -> Value {
    let mut pairs = pairs;
    pairs.sort_by_key(|(key, _)| *key);
    Value::Object(
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect::<Map<_, _>>(),
    )
}

/// `report.summary` with its `seq`.
fn summary(
    run: &Run,
    at: &str,
    id: &str,
    page: &str,
    seq: i64,
    redact: &dyn Fn(&str) -> String,
) -> Value {
    let clean = |text: &str| {
        let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Value::from(redact(&joined).chars().take(300).collect::<String>())
    };
    let items = |list: &[Item], kind: &str| {
        Value::Array(
            list.iter()
                .map(|item| {
                    let mut pairs = vec![
                        ("command", clean(&item.command)),
                        ("id", clean(&item.id)),
                        ("label", clean(&item.label)),
                    ];
                    if kind == "done" {
                        pairs.push(("evidence", clean(&item.evidence)));
                    }
                    if kind == "blockers" {
                        pairs.push(("why", clean(&item.why)));
                    }
                    object(pairs)
                })
                .collect(),
        )
    };
    object(vec![
        ("at", at.into()),
        ("blockers", items(&run.blockers, "blockers")),
        (
            "commands",
            Value::Array(run.commands.iter().map(|c| clean(c)).collect()),
        ),
        (
            "counts",
            object(run.counts.iter().map(|(k, n)| (*k, (*n).into())).collect()),
        ),
        ("done", items(&run.done, "done")),
        ("headline", clean(&run.headline)),
        ("id", id.into()),
        ("next", items(&run.next, "next")),
        ("page", page.into()),
        ("personal", true.into()),
        ("run", run.run.into()),
        ("seq", seq.into()),
        ("status", run.status().into()),
        ("title", clean(&run.title)),
    ])
}

/// `report.ID_RE`.
fn is_id(name: &str) -> bool {
    let digits = |part: &str, n: usize| part.len() == n && part.bytes().all(|b| b.is_ascii_digit());
    let mut parts: Vec<&str> = name.split('-').collect();
    let n = parts.len();
    // A trailing write number follows the date and the time.
    if n >= 4 && digits(parts[n - 2], 6) && digits(parts[n - 3], 8) {
        let last = parts.pop().unwrap_or("");
        if last.is_empty() || last.len() > 9 || !last.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    let n = parts.len();
    if n < 3 || !digits(parts[n - 1], 6) || !digits(parts[n - 2], 8) {
        return false;
    }
    let run = parts[..n - 2].join("-");
    (1..=31).contains(&run.len())
        && run.starts_with(|c: char| c.is_ascii_lowercase())
        && run
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

struct Kept {
    seq: i64,
    at: String,
    run: String,
    id: String,
}

/// `report.all_summaries`, newest first. A file that is not a whole record (a
/// folder, a link, an empty or cut write) is skipped and left as it is. None:
/// the folder cannot be read.
fn kept(folder: &Path) -> Option<Vec<Kept>> {
    let mut rows: Vec<Kept> = std::fs::read_dir(folder)
        .ok()?
        .map(|entry| entry.map(|entry| record(&entry.path())))
        .collect::<std::io::Result<Vec<_>>>()
        .ok()?
        .into_iter()
        .flatten()
        .collect();
    rows.sort_by(|a, b| (b.seq, &b.at).cmp(&(a.seq, &a.at)));
    Some(rows)
}

/// The record of one `<id>.json`; None for any other or damaged file.
fn record(path: &Path) -> Option<Kept> {
    let id = path
        .file_name()?
        .to_str()?
        .strip_suffix(".json")
        .filter(|id| is_id(id))?;
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let data: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let data = data.as_object()?;
    Some(Kept {
        seq: match data.get("seq") {
            None => 0,
            Some(seq) => seq.as_i64().or_else(|| seq.as_str()?.trim().parse().ok())?,
        },
        at: data.get("at").and_then(Value::as_str)?.to_owned(),
        run: data.get("run").and_then(Value::as_str)?.to_owned(),
        id: id.to_owned(),
    })
}

/// Whether `write` can serve this home. A caller asks before its own writes.
pub fn writable(root: &Path) -> bool {
    let folder = root.join("out").join("reports");
    // The summary holds the page path as text, and the page needs a folder
    // that can be written: the nearest one that exists.
    let open = folder.to_str().is_some()
        && folder.ancestors().find(|p| p.exists()).is_some_and(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_dir() && !m.permissions().readonly())
        });
    open && (!folder.exists() || kept(&folder).is_some())
        && ["latest.html", "latest.json"]
            .iter()
            .all(|name| replaceable(&folder.join(name)))
}

/// A file the page write can replace: absent, or one that opens for writing.
/// The open changes nothing.
fn replaceable(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => path.is_file() && std::fs::OpenOptions::new().append(true).open(path).is_ok(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// `report.write` into `<root>/out/reports`. None, before any write, when the
/// folder holds something Python would treat another way.
pub fn write(
    root: &Path,
    run: &Run,
    now: DateTime<FixedOffset>,
    version: &str,
    redact: &dyn Fn(&str) -> String,
) -> Option<Written> {
    write_with_drafts(root, run, now, version, redact, &[])
}

pub fn write_with_drafts(
    root: &Path,
    run: &Run,
    now: DateTime<FixedOffset>,
    version: &str,
    redact: &dyn Fn(&str) -> String,
    drafts: &[Value],
) -> Option<Written> {
    let folder = root.join("out").join("reports");
    // Each file is replaced whole, so a stopped run leaves no cut record.
    std::fs::create_dir_all(&folder).ok()?;
    // The name is chosen and the files are written under one lock, so two
    // writers in one second take two names (#3139). The collect page holds
    // the same lock.
    let _lock = careerbrew_vault::lock::acquire_parent(&folder.join("latest.json")).ok()?;
    let old = kept(&folder)?;
    let mut seq = 1 + old.iter().map(|row| row.seq).max().unwrap_or(0);
    let at = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let digits: String = at[..19].chars().filter(char::is_ascii_digit).collect();
    let base = format!("{}-{}-{}", run.run, digits.get(..8)?, digits.get(8..14)?);
    let prefix = format!("{base}-");
    // A damaged record is not in `old`, so look at the files too.
    let free = |id: &str| {
        ["html", "json"]
            .iter()
            .all(|kind| std::fs::symlink_metadata(folder.join(format!("{id}.{kind}"))).is_err())
    };
    let taken = old
        .iter()
        .any(|row| row.id == base || row.id.starts_with(&prefix))
        || !free(&base);
    let id = if taken {
        while !free(&format!("{base}-{seq}")) {
            seq += 1;
        }
        format!("{base}-{seq}")
    } else {
        base
    };
    let page = folder.join(format!("{id}.html"));
    let html = render(run, &now, &id, version, drafts);
    let data = dumps(&summary(run, &at, &id, page.to_str()?, seq, redact))?;
    write_bytes(&page, html.as_bytes()).ok()?;
    write_bytes(&folder.join(format!("{id}.json")), data.as_bytes()).ok()?;
    write_bytes(&folder.join("latest.html"), html.as_bytes()).ok()?;
    write_bytes(&folder.join("latest.json"), data.as_bytes()).ok()?;
    for row in old
        .iter()
        .filter(|row| row.run == run.run)
        .skip(KEEP_PER_RUN - 1)
    {
        let _ = std::fs::remove_file(folder.join(format!("{}.json", row.id)));
        let _ = std::fs::remove_file(folder.join(format!("{}.html", row.id)));
    }
    Some(Written {
        page,
        line: run.summary_line(),
        status: run.status(),
    })
}

/// `runs.MAX_NEXT`.
pub const MAX_NEXT: usize = 12;

/// Whether one meeting of the plan record covers its whole day.
pub fn out_all_day(plan: &Value) -> bool {
    let Some(day) = plan["day"].as_str() else {
        return false;
    };
    let covers = |meeting: &Value| {
        let start = meeting["start"].as_str().unwrap_or_default();
        let end = meeting["end"].as_str().unwrap_or_default();
        let starts = start.get(..10).is_some_and(|from| from < day)
            || start.get(..16) == Some(format!("{day}T00:00").as_str());
        starts && end.get(..10).is_some_and(|to| to > day)
    };
    plan["meetings"]
        .as_array()
        .is_some_and(|meetings| meetings.iter().any(covers))
}

/// Render only known source labels. A provider error may contain private text.
fn calendar_repair(error: &str) -> (String, &'static str) {
    let edit = "careerbrew data edit day/calendars.yaml";
    let (name, command) = match error {
        crate::meetings::RECONNECT => ("Outlook", "careerbrew connect outlook"),
        note if note.starts_with("graph:") => ("graph", edit),
        note if note.starts_with("ics:") => ("ics", edit),
        _ => ("subscription", edit),
    };
    (format!("Calendar {name} could not be read"), command)
}

/// Use fixed text for saved errors. Prefer a sign-in repair when only one fits.
pub fn saved_calendar_repair<'a>(errors: impl Iterator<Item = &'a str>) -> Option<String> {
    let note = errors.min_by_key(|note| *note != crate::meetings::RECONNECT)?;
    Some(repair_message(note))
}

fn repair_message(note: &str) -> String {
    let (label, command) = calendar_repair(note);
    format!("{label}. Run `{command}` in your terminal.")
}

/// A failure repeated on several days needs only one repair in the week.
pub fn week_repairs(calendar: &crate::meetings::Calendar, start: i64, days: i64) -> Vec<String> {
    let mut repairs = Vec::new();
    for day in start..start + days {
        for note in calendar.errors_on(day) {
            let message = if crate::meetings::damage::is_subscription_note(note) {
                note.clone()
            } else {
                repair_message(note)
            };
            if !repairs.contains(&message) {
                repairs.push(message);
            }
        }
    }
    repairs
}

/// `runs.day_plan` for the plan record the planner built. None refuses a
/// record of another shape.
pub fn day_plan(plan: &Value) -> Option<Run> {
    let day = plan["day"].as_str()?;
    let number = |key: &str| plan[key].as_i64();
    let (free, focus) = (number("free_minutes")?, number("focus_minutes")?);
    let calibration = &plan["calibration"];
    if !calibration.is_number() {
        return None;
    }
    let schedule = plan["schedule"].as_array()?;
    let meetings = plan["meetings"].as_array()?.len();
    let unplaced = plan["unplaced"].as_array()?;
    let figures = format!(
        "{meetings} meeting(s), {free} free min, {focus} focus min, estimates x{calibration}"
    );
    let mut done = vec![Item {
        id: "plan".into(),
        label: format!("Planned {day}"),
        evidence: format!("{} block(s) placed, {figures}", schedule.len()),
        command: format!("careerbrew day plan --date {day}"),
        ..Item::default()
    }];
    let mut first = None;
    for item in schedule {
        let start = item["start"].as_str()?.get(11..16)?;
        let end = item["end"].as_str()?.get(11..16)?;
        let task = item["task"].as_str()?;
        first.get_or_insert((task, start));
        let carried = if item["carry_over"] == true {
            " (carried over)"
        } else {
            ""
        };
        done.push(Item {
            id: task.into(),
            label: format!("{start}-{end} {task}{carried}"),
            evidence: item["reason"].as_str()?.into(),
            detail: item["title"].as_str()?.into(),
            ..Item::default()
        });
    }
    let mut blockers = Vec::new();
    for (n, error) in plan["calendar_errors"].as_array()?.iter().enumerate() {
        let error = error.as_str()?;
        let (label, command) = calendar_repair(error);
        blockers.push(Item {
            id: format!("calendar-{}", n + 1),
            label,
            why: error.into(),
            command: command.into(),
            ..Item::default()
        });
    }
    let mut next = Vec::new();
    if let Some((task, start)) = first {
        next.push(Item {
            id: "day-next".into(),
            label: format!("Start {task} at {start}"),
            command: "careerbrew day next".into(),
            ..Item::default()
        });
    }
    if out_all_day(plan) {
        next.insert(
            0,
            Item {
                id: "away".into(),
                label: crate::planner::AWAY.into(),
                command: "careerbrew open --view week".into(),
                ..Item::default()
            },
        );
    }
    for task in unplaced {
        let task = task.as_str()?;
        next.push(Item {
            id: format!("unplaced-{task}"),
            label: format!("No room today for {task}: split it or move its due date"),
            command: "careerbrew open --view week".into(),
            ..Item::default()
        });
    }
    if plan["calendar_connected"] == false {
        next.push(Item {
            id: "calendar".into(),
            label: "Connect a calendar, so meetings block time".into(),
            command: "careerbrew data edit day/calendars.yaml".into(),
            ..Item::default()
        });
    }
    next.truncate(MAX_NEXT);
    Some(Run {
        run: "day-plan",
        title: format!("Plan for {day}"),
        counts: vec![
            ("blocks", i64::try_from(schedule.len()).ok()?),
            ("meetings", i64::try_from(meetings).ok()?),
            ("free_minutes", free),
            ("focus_minutes", focus),
            ("unplaced", i64::try_from(unplaced.len()).ok()?),
        ],
        done,
        blockers,
        next,
        commands: vec!["careerbrew day plan".into()],
        headline: format!("plan for {day}: {figures}"),
    })
}

/// `runs.day_plan` for a plan with no event and no task, in a home with no
/// calendar.
pub fn empty_day_plan(day: &str, free: i64, focus: i64) -> Run {
    let headline =
        format!("plan for {day}: 0 meeting(s), {free} free min, {focus} focus min, estimates x1.0");
    Run {
        run: "day-plan",
        title: format!("Plan for {day}"),
        counts: vec![
            ("blocks", 0),
            ("meetings", 0),
            ("free_minutes", free),
            ("focus_minutes", focus),
            ("unplaced", 0),
        ],
        done: vec![Item {
            id: "plan".into(),
            label: format!("Planned {day}"),
            evidence: format!(
                "0 block(s) placed, 0 meeting(s), {free} free min, {focus} focus min, estimates x1.0"
            ),
            command: format!("careerbrew day plan --date {day}"),
            ..Item::default()
        }],
        next: vec![Item {
            id: "calendar".into(),
            label: "Connect a calendar, so meetings block time".into(),
            command: "careerbrew data edit day/calendars.yaml".into(),
            ..Item::default()
        }],
        commands: vec!["careerbrew day plan".into()],
        headline,
        ..Run::default()
    }
}
