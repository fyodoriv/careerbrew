//! The write path of `work project absorb` and the `--since` check of
//! `work linkedin`, served for `rust-28e` (#452) through
//! `rust28ework::run`, which owns both route keys.
//!
//! Python's `cmd_work_project` (`absorb`), `cmd_work_linkedin`
//! (`src/careerbrew/cli.py`), `research.absorb` and `research.match_project`
//! (`work/research.py`), and the `@_writes` writers `link_task`,
//! `add_source` and `check` (`work/projects.py`) are the reference.
//!
//! `work project absorb [<project>] <ref>` is served when stdout is no
//! terminal and no plugin is installed (so `may_show_business()` is false
//! and nothing is read), the ref is a task id, a tracker key or a
//! `#channel`, and the saved projects have the shapes Python reads:
//! - a task id: `link_task` under the project lock (its errors too);
//! - a tracker key or a channel: `add_source` when the source is new (only
//!   when `normalize_sources` would change nothing), then `check` with the
//!   "ref only" status, stamped with `calendar.now()` in UTC; a source the
//!   owner marked as a reference only prints its note;
//! - the "no project matches", tie and unknown-project lines, which Python
//!   raises before any writer, so no lock is taken.
//!
//! The writes take `work/.projects.yaml.lock` as `projects.locked()` does,
//! decide again from the records read under it, and save only when both
//! plans agree. A sealed folder is written through the vault store too.
//!
//! `work linkedin --since <text>` that is not a `YYYY-MM-DD` date prints
//! Python's line (exit 2). Every other linkedin form calls the model route
//! and goes to Python.
use super::rust24::{
    absent, emit_json, get, get_mut, load_projects, make_dirs, plain_map, pop, printable,
    project_error, put, quoted, record_mut, said, save_yaml, task_ids, truthy, under_lock,
    unknown_text, vault_context, zone_safe, Pairs,
};
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::path::Path;

/// The status `research.absorb` stamps when reading business data is off.
const REF_ONLY: &str = "absorbed: ref only (reading business data is off)";

/// What one absorb does with the records it loaded.
#[derive(PartialEq)]
enum Plan {
    /// A `ProjectError`; `locked` when a `@_writes` writer raises it.
    Error { message: String, locked: bool },
    /// Lines only: nothing is written and no lock is taken.
    Print(String),
    /// The `projects.yaml` text to save, the lines, and the event rows.
    Save {
        yaml: String,
        out: String,
        events: Vec<Vec<(&'static str, String)>>,
    },
}

/// `work project absorb [<project>] <ref>`.
pub(super) fn absorb(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // `read_allowed=may_show_business()`: false only with no terminal, no
    // owner UI (never on the CLI) and no plugin policy.
    if ctx.env.stdout_is_terminal || !absent(&ctx.root.join("plugins.lock.json")) {
        return None;
    }
    let first = args.text("first")?;
    // `(a.first, a.second) if a.second else (None, a.first)`.
    let (named, reference) = match args.text("second").filter(|s| !s.is_empty()) {
        Some(second) => (Some(first).filter(|n| !n.is_empty()), second),
        None => (None, first),
    };
    if named.is_some_and(|n| !printable(n)) {
        return None;
    }
    let (kind, norm) = detect(reference)?;
    let vault = vault_context()?;
    let store = vault.store();
    let work = ctx.root.join("work");
    if !(work.is_dir() || absent(&work)) {
        return None;
    }
    let stamp = if kind == "task" {
        String::new()
    } else {
        utc_now(ctx, &store)?
    };
    let plan = || -> Option<Plan> {
        let every = load_projects(&store, &ctx.root)?;
        let name = match named {
            Some(name) => name.to_owned(),
            None => match matched(&every, kind, &norm)? {
                Ok(name) => name,
                Err(message) => {
                    return Some(Plan::Error {
                        message,
                        locked: false,
                    })
                }
            },
        };
        if kind == "task" {
            link(&store, ctx, every, &name, &norm)
        } else {
            add_and_check(every, &name, kind, &norm, &stamp)
        }
    };
    let first = plan()?;
    match &first {
        Plan::Error {
            message,
            locked: false,
        } => {
            make_dirs(&ctx.root, &["work"])?;
            project_error(ctx, message)
        }
        Plan::Print(out) => {
            make_dirs(&ctx.root, &["work"])?;
            said(out.clone(), 0)
        }
        _ => {
            let file = work.join("projects.yaml");
            let done = under_lock(ctx, || -> Option<Plan> {
                let again = plan()?;
                if again != first {
                    return None;
                }
                if let Plan::Save { yaml, .. } = &again {
                    store.write_text(&file, yaml).ok()?;
                }
                Some(again)
            })??;
            match done {
                Plan::Save { out, events, .. } => {
                    for fields in &events {
                        emit_json(ctx, "work.project", fields);
                    }
                    said(out, 0)
                }
                Plan::Error { message, .. } => project_error(ctx, &message),
                Plan::Print(_) => None,
            }
        }
    }
}

/// `projects.link_task(name, task_id)`, then absorb's line.
fn link(
    store: &Store,
    ctx: &Ctx,
    mut every: Vec<(String, Canon)>,
    name: &str,
    task: &str,
) -> Option<Plan> {
    let ids = task_ids(store, &ctx.root)?;
    if !ids.iter().any(|id| id == task) {
        return Some(Plan::Error {
            message: format!(
                "unknown task {task} (fix: `careerbrew work task \"<title>\" --hours <h>` first)"
            ),
            locked: true,
        });
    }
    if let Some(message) = unknown_text(&every, name)? {
        return Some(Plan::Error {
            message,
            locked: true,
        });
    }
    let record = record_mut(&mut every, name)?;
    let Some(Canon::List(tasks)) = get_mut(record, "tasks") else {
        return None;
    };
    let id = Canon::Str(task.into());
    if !tasks.contains(&id) {
        tasks.push(id);
    }
    Some(Plan::Save {
        yaml: save_yaml(&every)?,
        out: format!("absorbed task {task} into {name}\n"),
        events: Vec::new(),
    })
}

/// A source's `kind` and `ref`, when both are strings.
fn kind_ref(source: &Canon) -> Option<(&str, &str)> {
    let pairs = plain_map(source)?;
    match (get(pairs, "kind")?, get(pairs, "ref")?) {
        (Canon::Str(kind), Canon::Str(reference)) => Some((kind, reference)),
        _ => None,
    }
}

/// A record's `sources` list, every one a map with string kind and ref.
fn sources_of(record: &Canon) -> Option<&Vec<Canon>> {
    match get(plain_map(record)?, "sources")? {
        Canon::List(items) if items.iter().all(|s| kind_ref(s).is_some()) => Some(items),
        _ => None,
    }
}

/// `research.absorb` for a tracker key or a channel, with reading off.
fn add_and_check(
    mut every: Vec<(String, Canon)>,
    name: &str,
    kind: &str,
    norm: &str,
    stamp: &str,
) -> Option<Plan> {
    // `projects._get(projects._load(), name)`, before any writer.
    if let Some(message) = unknown_text(&every, name)? {
        return Some(Plan::Error {
            message,
            locked: false,
        });
    }
    let sources = sources_of(&every.iter().find(|(n, _)| n == name)?.1)?;
    let exists = sources.iter().any(|s| kind_ref(s) == Some((kind, norm)));
    let mut events = Vec::new();
    if !exists {
        // `add_source`: `normalize_sources()` must change nothing.
        for (_, record) in &every {
            let mut seen: Vec<(&str, &str)> = Vec::new();
            for source in sources_of(record)? {
                let (k, r) = kind_ref(source)?;
                let reference = get(plain_map(source)?, "reference");
                kept_as_is(k, r, reference)?;
                if seen.contains(&(k, r)) {
                    return None;
                }
                seen.push((k, r));
            }
        }
        let record = record_mut(&mut every, name)?;
        let proposed = match get(record, "proposed") {
            None => Vec::new(),
            Some(Canon::List(items)) => {
                let mut kept = Vec::new();
                for item in items {
                    let pairs = plain_map(item)?;
                    let same = get(pairs, "kind")? == &Canon::Str(kind.into())
                        && get(pairs, "ref")? == &Canon::Str(norm.into());
                    if !same {
                        kept.push(item.clone());
                    }
                }
                kept
            }
            Some(_) => return None,
        };
        let Some(Canon::List(list)) = get_mut(record, "sources") else {
            return None;
        };
        list.push(Canon::Map(vec![
            (Canon::Str("kind".into()), Canon::Str(kind.into())),
            (Canon::Str("ref".into()), Canon::Str(norm.into())),
            (Canon::Str("checked_at".into()), Canon::Null),
            (Canon::Str("status".into()), Canon::Str(String::new())),
        ]));
        put(record, "proposed", Canon::List(proposed));
        events.push(vec![("action", quoted("source")), ("status", quoted("ok"))]);
    }
    let lines = |note: &str| format!("absorbed {kind} {norm} into {name}\nnote: {note}\n");
    let record = record_mut(&mut every, name)?;
    let Some(Canon::List(list)) = get_mut(record, "sources") else {
        return None;
    };
    let src = list.iter().find(|s| kind_ref(s) == Some((kind, norm)))?;
    if get(plain_map(src)?, "reference") == Some(&Canon::Bool(true)) {
        // Only a saved source can be marked, so nothing was added.
        if !events.is_empty() {
            return None;
        }
        return Some(Plan::Print(lines(
            "kept as a reference (marked as a reference): careerbrew never reads it and it never goes stale",
        )));
    }
    // `projects.check(name, norm, REF_ONLY)`: every source saved as `norm`.
    let mut hits = 0usize;
    for source in list.iter_mut() {
        let Canon::Map(pairs) = source else {
            return None;
        };
        if get(pairs, "ref") != Some(&Canon::Str(norm.into())) {
            continue;
        }
        hits += 1;
        put(pairs, "checked_at", Canon::Str(stamp.into()));
        pop(pairs, "stale_reason");
        put(pairs, "status", Canon::Str(REF_ONLY.into()));
    }
    events.push(vec![
        ("action", quoted("check")),
        ("count", hits.to_string()),
        ("status", quoted("ok")),
    ]);
    Some(Plan::Save {
        yaml: save_yaml(&every)?,
        out: lines("reading business data is off here: stored the ref and date only (run it in your terminal, or a plugin sets agent_may_read_business)"),
        events,
    })
}

/// Some when `normalize_sources` keeps this source's ref as saved: Python's
/// `_source_ref(kind, ref)` returns it unchanged. None for every ref it
/// would change and every ref this port cannot judge (a link, a file).
fn kept_as_is(kind: &str, reference: &str, marked: Option<&Canon>) -> Option<()> {
    if marked == Some(&Canon::Bool(true)) && kind != "tracker" {
        return Some(());
    }
    if !printable(reference) || reference.trim() != reference {
        return None;
    }
    if kind == "memory" {
        return Some(());
    }
    if kind == "chat" && channel_id(reference) {
        return None;
    }
    if reference.contains("://") || reference.starts_with('~') {
        return None;
    }
    if let Some((found, normalized)) = detect(reference) {
        return (found != kind || normalized == reference).then_some(());
    }
    // `Path(r).is_file()` makes it a doc, resolved: only a doc changes.
    if Path::new(reference).is_file() && kind == "doc" {
        return None;
    }
    Some(())
}

/// `re.fullmatch(r"#[CGD][A-Z0-9]+", ref)`.
fn channel_id(reference: &str) -> bool {
    let Some(rest) = reference.strip_prefix('#') else {
        return false;
    };
    let mut chars = rest.chars();
    matches!(chars.next(), Some('C' | 'G' | 'D'))
        && !rest[1..].is_empty()
        && rest[1..]
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `research.detect` for a task id, a tracker key or a `#channel` with
/// ASCII word characters: (kind, normalized ref); None for anything else.
fn detect(reference: &str) -> Option<(&'static str, String)> {
    if reference.is_empty() || !printable(reference) || reference.trim() != reference {
        return None;
    }
    let upper_digits = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    if let Some(rest) = reference.strip_prefix('t') {
        if rest.len() >= 3 && rest.chars().all(|c| c.is_ascii_digit()) {
            return Some(("task", reference.to_owned()));
        }
    }
    if let Some(rest) = reference.strip_prefix('#') {
        let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        if rest.is_empty() || !rest.chars().all(word) {
            return None;
        }
        if channel_id(reference) {
            return Some(("chat", rest.to_owned()));
        }
        return Some(("chat", reference.to_owned()));
    }
    if let Some((key, number)) = reference.split_once('-') {
        let lead = key.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        if lead
            && key.len() >= 2
            && upper_digits(&key[1..])
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
        {
            return Some(("tracker", reference.to_owned()));
        }
    }
    None
}

/// `research._tokens` of a ref absorb can match: one token.
fn token(kind: &str, reference: &str) -> String {
    match kind {
        "tracker" => format!("tracker:{}", reference.split('-').next().unwrap_or("")),
        "chat" => format!("chat:{}", reference.to_ascii_lowercase()),
        _ => format!("{kind}:{reference}"),
    }
}

/// Whether a saved source's `_tokens` hold `mine`. A repo or url source's
/// tokens start with `repo:` or `host:`, which `mine` never does.
fn shares(kind: &str, reference: &str, mine: &str) -> Option<bool> {
    match kind {
        "repo" | "url" => Some(false),
        "chat" if !printable(reference) => None,
        _ => Some(token(kind, reference) == mine),
    }
}

/// `research.match_project(kind, norm)`: Ok(name), or Err with the
/// `ProjectError` text of no match or a tie.
fn matched(every: &[(String, Canon)], kind: &str, norm: &str) -> Option<Result<String, String>> {
    let mine = token(kind, norm);
    let lower = norm.to_ascii_lowercase();
    let mut scores: Vec<(&str, usize)> = Vec::new();
    for (name, record) in every {
        if !printable(name) {
            return None;
        }
        if get(plain_map(record)?, "archived_at").is_some_and(truthy) {
            continue;
        }
        let mut score = 0usize;
        for source in sources_of(record)? {
            let (k, r) = kind_ref(source)?;
            if shares(k, r, &mine)? {
                score += 1;
            }
        }
        if lower.contains(name.as_str()) {
            score += 1;
        }
        if score > 0 {
            scores.push((name, score));
        }
    }
    let Some(best) = scores.iter().map(|(_, s)| *s).max() else {
        return Some(Err(format!(
            "no project matches {norm} (fix: name it: careerbrew work project absorb <project> {norm})"
        )));
    };
    let mut top: Vec<&str> = scores
        .iter()
        .filter(|(_, s)| *s == best)
        .map(|(n, _)| *n)
        .collect();
    top.sort_unstable();
    if top.len() > 1 {
        return Some(Err(format!(
            "{norm} matches {} equally (fix: name one: careerbrew work project absorb <project> {norm})",
            top.join(", ")
        )));
    }
    Some(Ok(top[0].to_owned()))
}

/// `calendar.now().astimezone(UTC).isoformat(timespec="seconds")`.
fn utc_now(ctx: &Ctx, store: &Store) -> Option<String> {
    use chrono::TimeZone;
    let settings: Pairs = match store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?
    {
        value @ Canon::Map(_) => plain_map(&value)?.clone(),
        Canon::Null => Vec::new(),
        _ => return None,
    };
    if !zone_safe(&settings) {
        return None;
    }
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let at = match std::env::var("CAREERBREW_NOW") {
        Ok(pinned) if !pinned.is_empty() => {
            let aware = chrono::DateTime::parse_from_str(&pinned, "%Y-%m-%dT%H:%M:%S%:z")
                .or_else(|_| chrono::DateTime::parse_from_str(&pinned, "%Y-%m-%dT%H:%M%:z"));
            match aware {
                Ok(at) => at,
                Err(_) => {
                    let naive = chrono::NaiveDateTime::parse_from_str(&pinned, "%Y-%m-%dT%H:%M:%S")
                        .or_else(|_| {
                            chrono::NaiveDateTime::parse_from_str(&pinned, "%Y-%m-%dT%H:%M")
                        })
                        .ok()?;
                    zone.from_local_datetime(&naive).single()?.fixed_offset()
                }
            }
        }
        _ => chrono::Utc::now().with_timezone(&zone).fixed_offset(),
    };
    Some(
        at.with_timezone(&chrono::Utc)
            .format("%Y-%m-%dT%H:%M:%S+00:00")
            .to_string(),
    )
}

/// `work linkedin --since <text>`: Python's line for a value that is not a
/// `YYYY-MM-DD` date `date.fromisoformat` reads; None for every other form.
pub(super) fn linkedin(args: &Parsed, _ctx: &Ctx) -> Option<Outcome> {
    let since = args.text("since").filter(|s| !s.is_empty())?;
    // `\d` takes other scripts' digits too: leave those to Python.
    if !since.is_ascii() || valid_day(since) {
        return None;
    }
    said(
        "--since takes a date as YYYY-MM-DD, such as 2026-09-01\n".to_owned(),
        2,
    )
}

/// `re.fullmatch(r"\d{4}-\d{2}-\d{2}", s)` and `date.fromisoformat(s)`.
pub(super) fn valid_day(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |from: usize, to: usize| -> Option<u32> {
        let part = &text[from..to];
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day)) = (num(0, 4), num(5, 7), num(8, 10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}
