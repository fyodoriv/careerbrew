//! Native CLI handlers owned by `rust-17` (see `steps/mod.rs`): the
//! results of the day (`day results`) and the promise list (`work
//! promise list`).
//!
//! Promise outcomes and stats read committed observations under the
//! sent-day and feed locks. Corrections recheck the original project.
//! Terminal decisions require --yes.
//!
//! Each `say` text is redacted as Python does it (`Said`); the terms are
//! read before any write.
//!
//! Readers refuse (exit 64, Python runs it) when the clock
//! is a form the two sides read differently (`rust16::pin_clock`),
//! and when a stored value has a type or shape Python would print, sort or
//! fail on differently. The promise writers (`add`, `done`, `dropped`,
//! `step`) are served by `rust16`.
use super::rust16::{day_form, logged, out, pin_clock, printed, Canon};
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::handover::blame;
use crate::Outcome;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust17.rs`.
pub const COMMANDS: &[&str] = &[
    "day.results",
    "work.promise.list",
    "day.pm-sent",
    "work.promise.outcomes",
    "work.promise.stats",
    "work.promise.accept",
    "learn.answer",
    "learn.start",
    "learn.tour.add",
    "learn.replay.list",
    "learn.replay.start",
    "learn.replay.check",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-17",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let started = std::time::Instant::now();
    if name.starts_with("learn.") {
        // As in `rust12`: Python stops on a damaged `settings.yaml` (#2139).
        super::rust16::zone_settings(&ctx.root)?;
        return learnw::run(name, args, ctx);
    }
    // Read before any write: this refusal must come first.
    let terms = ctx.say_terms()?;
    let json = args.flag("json");
    match name {
        // The readers print one `say` text per row: the guarded form.
        "day.results" => {
            let (result, shown) = results(args, ctx, &terms)?;
            if result.code != 0 {
                return Some(result);
            }
            let result = if shown {
                result
            } else {
                super::said(result, &terms, Said::Unknown)?
            };
            if !ctx.root.join("day").is_dir() {
                super::rust24::make_dirs(&ctx.root, &["day"])?;
            }
            Some(result)
        }
        "work.promise.list" => logged(
            "work.promise",
            promise_list(args, ctx, &terms)?,
            ctx,
            started,
        ),
        "day.pm-sent" => super::said(pm_sent(args, ctx)?, &terms, Said::One),
        "work.promise.outcomes" => logged(
            "work.promise",
            printed(
                outcome_read(args, ctx, outcomes_cmd)?,
                &terms,
                json,
                Said::Unknown,
            )?,
            ctx,
            started,
        ),
        // Fixed key names and numbers: each line is one `say` text.
        "work.promise.stats" => logged(
            "work.promise",
            printed(
                outcome_read(args, ctx, stats_cmd)?,
                &terms,
                json,
                Said::Lines,
            )?,
            ctx,
            started,
        ),
        "work.promise.accept" => logged(
            "work.promise",
            super::said(accept_cmd(args, ctx)?, &terms, Said::One)?,
            ctx,
            started,
        ),
        _ => None,
    }
}

fn store_of() -> Option<careerbrew_vault::transfer::Context> {
    careerbrew_vault::transfer::Context::from_env().ok()
}

/// A map's value for `key`, or Err when the map holds that key twice or a
/// key that is not a string (PyYAML and `json.loads` keep the last one, or
/// a non-string key Python compares differently).
fn lookup<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Result<Option<&'a Canon>, ()> {
    let mut found = None;
    for (k, v) in pairs {
        let Canon::Str(name) = k else {
            return Err(());
        };
        if name == key {
            if found.is_some() {
                return Err(());
            }
            found = Some(v);
        }
    }
    Ok(found)
}

/// Unique string keys only.
fn plain_keys(pairs: &[(Canon, Canon)]) -> Option<()> {
    let mut seen: Vec<&str> = Vec::new();
    for (k, _) in pairs {
        let Canon::Str(name) = k else {
            return None;
        };
        if seen.contains(&name.as_str()) {
            return None;
        }
        seen.push(name);
    }
    Some(())
}

/// Python truthiness of a stored value; None for a float (refused).
fn truthy(value: Option<&Canon>) -> Option<bool> {
    Some(match value {
        None | Some(Canon::Null) => false,
        Some(Canon::Bool(b)) => *b,
        Some(Canon::Int(n)) => n.to_string() != "0",
        Some(Canon::Float(_)) => return None,
        Some(Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s)) => !s.is_empty(),
        Some(Canon::List(items)) => !items.is_empty(),
        Some(Canon::Map(pairs)) => !pairs.is_empty(),
    })
}

// ---------- day results ----------

/// Line breaks `str.splitlines` splits on and `str::lines` does not.
fn odd_breaks(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\r' | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        )
    })
}

fn missing_results_key(command: &str, ctx: &Ctx) -> Option<Outcome> {
    ctx.python_error(
        command,
        "vaulterror",
        "the key is missing but data files are encrypted (fix: restore the key from your password manager)",
    )
}

fn results(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<(Outcome, bool)> {
    let visible = ctx.terminal() || (args.flag("show") && ctx.business_visibility()?);
    let show = args.flag("show") && visible;
    // Python cannot print a stored kind where stdout is not UTF-8.
    if visible && !super::unowned::utf8_stdout() {
        return None;
    }
    let root = ctx.root.as_path();
    let day = match args.text("date") {
        // `date.fromisoformat` takes other forms too (`20261120`, a week
        // date); only the plain form is served. Year 0 too: chrono reads
        // it, `date.fromisoformat` raises.
        Some(text) => {
            if !day_form(text) || text.starts_with("0000") {
                let compact = text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit());
                if compact || week_form(text) {
                    return blame("result date uses a compact or ISO week form");
                }
                return None;
            }
            careerbrew_projects::date(text).ok()?.to_string()
        }
        None => {
            pin_clock(root)?;
            careerbrew_workday::today().to_string()
        }
    };
    let vault = store_of()?;
    let rows = match result_rows(&vault.store(), root, &day) {
        Ok(rows) => rows,
        // Both a linked day folder and an individually linked log can
        // hold sealed data outside the paths scanned by the key provider.
        Err(
            careerbrew_vault::atomic::StoreError::Vault
            | careerbrew_vault::atomic::StoreError::NoKey,
        ) if !vault.key_file.try_exists().ok()? => {
            return Some((missing_results_key("day.results", ctx)?, false));
        }
        Err(_) => return Some((results_recovery(), false)),
    };
    let Some((count, summary)) = result_summary(&rows) else {
        return Some((results_recovery(), false));
    };
    let mut stdout = format!(
        "results of {day}: {} item(s): {}\n",
        count,
        if summary.is_empty() { "none" } else { &summary }
    );
    if show {
        if args.text("date").is_some() {
            super::rust16::zone_settings(root)?;
        }
        stdout = super::say_text(stdout.strip_suffix('\n')?, terms);
        result_titles(
            &rows,
            careerbrew_tutor::local_zone(root),
            terms,
            &mut stdout,
        )?;
    } else if args.flag("show") {
        stdout.push_str("titles hidden: stdout is not a terminal and no plugin policy allows agents to read business data\n");
    }
    Some((out(stdout, 0), show))
}

fn results_recovery() -> Outcome {
    out(
        "error: saved day results cannot be read. Restore the day results log from a readable backup and rerun `careerbrew day results`.\n".into(),
        2,
    )
}

fn result_titles(
    rows: &[Canon],
    zone: chrono_tz::Tz,
    terms: &[String],
    stdout: &mut String,
) -> Option<()> {
    use careerbrew_workexec::{parse_iso, Stamp};
    use chrono::{Datelike, Offset};
    let mut timed = Vec::with_capacity(rows.len());
    for row in rows {
        let Canon::Map(pairs) = row else { return None };
        let text = stored_text(lookup(pairs, "at").ok()?)?;
        // Python puts undated rows first and uses fold=0 for a repeated hour.
        let at = if !text.bytes().any(|c| c.is_ascii_digit()) {
            None
        } else {
            Some(match parse_iso(text)? {
                Stamp::Aware(at) => at.with_timezone(&zone).fixed_offset(),
                Stamp::Naive(at) => match at.and_local_timezone(zone).earliest() {
                    Some(local) => local.fixed_offset(),
                    None => {
                        // Python's fold=0 keeps the wall time and uses the offset before the gap.
                        let (_, prior) = chrono_tz::GapInfo::new(&at, &zone)?.begin?;
                        at.and_local_timezone(prior.fix()).single()?
                    }
                },
            })
        };
        if at.is_some_and(|local| !(1..=9999).contains(&local.year())) {
            return None;
        }
        let kind = match lookup(pairs, "kind").ok()? {
            None => "None",
            Some(Canon::Str(kind)) => kind.as_str(),
            _ => return None,
        };
        let title = match lookup(pairs, "title").ok()? {
            None => "",
            Some(Canon::Str(title)) => title.as_str(),
            _ => return None,
        };
        if kind.chars().any(char::is_control)
            || title.char_indices().any(|(i, c)| match c {
                '\n' | '\t' => false,
                '\r' => !title[i + 1..].starts_with('\n'),
                _ => c.is_control(),
            })
        {
            return None;
        }
        timed.push((at, kind, title));
    }
    timed.sort_by_key(|(at, _, _)| *at);
    for (at, kind, title) in timed {
        let when = at
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_default();
        stdout.push_str(&super::say_text(
            &format!("- {when} [{kind}] {title}"),
            terms,
        ));
    }
    Some(())
}

/// The counts of a day's log for `command`, or its answer when the key of a
/// sealed log is gone.
pub(super) fn summary(command: &str, ctx: &Ctx, day: &str) -> Option<Result<String, Outcome>> {
    use careerbrew_vault::atomic::StoreError;
    let vault = store_of()?;
    match result_rows(&vault.store(), &ctx.root, day) {
        Ok(rows) => result_summary(&rows).map(|(_, text)| Ok(text)),
        Err(StoreError::Vault | StoreError::NoKey) if !vault.key_file.try_exists().ok()? => {
            missing_results_key(command, ctx).map(Err)
        }
        Err(_) => None,
    }
}

fn result_rows(
    store: &careerbrew_vault::store::Store<'_>,
    root: &std::path::Path,
    day: &str,
) -> Result<Vec<Canon>, careerbrew_vault::atomic::StoreError> {
    store.read_jsonl(&root.join(format!("day/{day}.jsonl")), false)
}

fn result_summary(rows: &[Canon]) -> Option<(usize, String)> {
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for row in rows {
        let Canon::Map(pairs) = row else {
            return None;
        };
        let kind = match lookup(pairs, "kind").ok()? {
            None => "other".to_owned(),
            Some(Canon::Str(kind)) => kind.clone(),
            Some(_) => return None,
        };
        match kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => kinds.push((kind, 1)),
        }
    }
    let summary = kinds
        .iter()
        .map(|(k, n)| format!("{k}={n}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some((rows.len(), summary))
}

// ---------- work promise list ----------

const STEPS: [&str; 3] = ["research", "draft", "status"];

const STEP_TEXT: &str = "{\"research\": \"research what the promise needs (the thread, the links, the code)\", \"draft\": \"draft the follow-up message (a draft only; the owner sends it)\", \"status\": \"report status to the owner\"}";

/// One row of `promises.view(..., business=False)`.
struct Row {
    name: String,
    due: String,
    overdue: bool,
    made_at: String,
    event: String,
    url: String,
    parent: String,
    /// `steps` already as Python's `json.dumps` prints it.
    steps: String,
    next: &'static str,
    closed: String,
    /// Business text: printed only where business data shows.
    title: String,
    to: String,
    /// A sent ask; printed only when true.
    ask: bool,
}

/// A stored string field: absent gives `default`; anything but a string is
/// refused.
fn string_of(value: Option<&Canon>) -> Option<String> {
    match value {
        None => Some(String::new()),
        Some(Canon::Str(text)) => Some(text.clone()),
        Some(_) => None,
    }
}

/// `json.dumps` of a stored value; None for a form whose spelling could
/// differ (a float, a date, a non-string or repeated key).
fn canon_json(value: &Canon, out: &mut String) -> Option<()> {
    match value {
        Canon::Null => out.push_str("null"),
        Canon::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Canon::Int(n) => out.push_str(&n.to_string()),
        Canon::Str(text) => crate::render::py_string(text, out),
        Canon::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                canon_json(item, out)?;
            }
            out.push(']');
        }
        Canon::Map(pairs) => {
            plain_keys(pairs)?;
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                canon_json(key, out)?;
                out.push_str(": ");
                canon_json(item, out)?;
            }
            out.push('}');
        }
        Canon::Float(_) | Canon::Date(_) | Canon::DateTime(_) => return None,
    }
    Some(())
}

/// `show` reads the title and who it was made to; they stay empty without it.
fn row_of(name: &str, project: &Canon, today: &str, show: bool) -> Option<Option<Row>> {
    let Canon::Map(p) = project else {
        return None;
    };
    plain_keys(p)?;
    let get = |key: &str| lookup(p, key).ok().flatten();
    if !matches!(get("kind"), Some(Canon::Str(kind)) if kind == "promise") {
        // Python skips it without reading anything else.
        return Some(None);
    }
    let archived = truthy(get("archived_at"))?;
    let promise: &[(Canon, Canon)] = match get("promise") {
        Some(Canon::Map(pairs)) => pairs,
        None => &[],
        Some(v) if !truthy(Some(v))? => &[],
        Some(_) => return None,
    };
    plain_keys(promise)?;
    let pget = |key: &str| lookup(promise, key).ok().flatten();
    let due = match pget("due") {
        Some(Canon::Str(text)) => text.clone(),
        None => String::new(),
        Some(v) if !truthy(Some(v))? => String::new(),
        Some(_) => return None,
    };
    let mut url = String::new();
    match get("sources") {
        Some(Canon::List(sources)) => {
            for source in sources {
                let Canon::Map(s) = source else {
                    return None;
                };
                plain_keys(s)?;
                let kind = lookup(s, "kind").ok()?;
                if matches!(kind, Some(Canon::Str(k)) if k == "chat" || k == "url") {
                    url = string_of(Some(lookup(s, "ref").ok()??))?;
                    break;
                }
                if !matches!(kind, None | Some(Canon::Str(_) | Canon::Null)) {
                    return None;
                }
            }
        }
        None => {}
        Some(v) if !truthy(Some(v))? => {}
        Some(_) => return None,
    }
    let (steps, next) = match pget("steps") {
        Some(Canon::Map(pairs)) => {
            let mut text = String::new();
            canon_json(&Canon::Map(pairs.clone()), &mut text)?;
            let done = |step: &str| {
                pairs
                    .iter()
                    .any(|(k, _)| matches!(k, Canon::Str(s) if s == step))
            };
            (
                text,
                STEPS.into_iter().find(|s| !done(s)).unwrap_or("status"),
            )
        }
        None => ("{}".to_owned(), "research"),
        Some(v) if !truthy(Some(v))? => ("{}".to_owned(), "research"),
        Some(_) => return None,
    };
    let ask = truthy(pget("ask"))?;
    let closed = if archived {
        string_of(pget("closed"))?
    } else {
        String::new()
    };
    Some(Some(Row {
        name: name.to_owned(),
        overdue: !due.is_empty() && due.as_str() < today,
        due,
        made_at: string_of(pget("made_at"))?,
        event: string_of(pget("event"))?,
        url,
        parent: string_of(get("parent"))?,
        steps,
        next,
        closed,
        ask,
        title: if show {
            string_of(get("title"))?
        } else {
            String::new()
        },
        to: if show {
            string_of(pget("to"))?
        } else {
            String::new()
        },
    }))
}

fn promise_list(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if super::rust28c::plugin_folder_missing(ctx) {
        return None;
    }
    let show = ctx.terminal()
        || careerbrew_setup::plugins::effective_policy()
            .ok()?
            .get("agent_may_read_business")?
            .as_bool()?;
    // Python cannot print stored text where stdout is not UTF-8.
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let root = ctx.root.as_path();
    super::rust16::pin_local_clock(root)?;
    let today = careerbrew_workday::today().to_string();
    let include_closed = args.flag("all");
    let context = store_of()?;
    let data = context
        .store()
        .read_yaml(&root.join("work/projects.yaml"), Canon::Null, false)
        .ok()?;
    let projects: &[(Canon, Canon)] = match &data {
        Canon::Map(top) => {
            plain_keys(top)?;
            match lookup(top, "projects").ok()? {
                Some(Canon::Map(pairs)) => pairs,
                None => &[],
                Some(v) if !truthy(Some(v))? => &[],
                Some(_) => return None,
            }
        }
        other if !truthy(Some(other))? => &[],
        _ => return None,
    };
    plain_keys(projects)?;
    let mut rows = Vec::new();
    for (name, project) in projects {
        let Canon::Str(name) = name else {
            return None;
        };
        if let Canon::Map(p) = project {
            if !include_closed {
                let archived = truthy(lookup(p, "archived_at").ok()?)?;
                let promise =
                    matches!(lookup(p, "kind").ok()?, Some(Canon::Str(k)) if k == "promise");
                if promise && archived {
                    continue;
                }
            }
        }
        let project = super::rust16::promise_dates_as_text(project);
        if let Some(row) = row_of(name, &project, &today, show)? {
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| {
        let key = |r: &Row| {
            (
                !r.closed.is_empty(),
                r.due.is_empty(),
                r.due.clone(),
                r.made_at.clone(),
                r.name.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    let mut stdout = String::new();
    if args.flag("json") {
        stdout.push_str("{\"promises\": [");
        for (i, r) in rows.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            let s = &mut stdout;
            s.push_str("{\"name\": ");
            crate::render::py_string(&r.name, s);
            s.push_str(", \"due\": ");
            crate::render::py_string(&r.due, s);
            s.push_str(if r.overdue {
                ", \"overdue\": true, \"made_at\": "
            } else {
                ", \"overdue\": false, \"made_at\": "
            });
            crate::render::py_string(&r.made_at, s);
            s.push_str(", \"event\": ");
            crate::render::py_string(&r.event, s);
            s.push_str(", \"url\": ");
            crate::render::py_string(&r.url, s);
            s.push_str(", \"parent\": ");
            crate::render::py_string(&r.parent, s);
            s.push_str(", \"steps\": ");
            s.push_str(&r.steps);
            s.push_str(", \"next\": ");
            crate::render::py_string(r.next, s);
            s.push_str(", \"closed\": ");
            crate::render::py_string(&r.closed, s);
            if show {
                s.push_str(", \"title\": ");
                crate::render::py_string(&r.title, s);
                s.push_str(", \"to\": ");
                crate::render::py_string(&r.to, s);
            }
            if r.ask {
                s.push_str(", \"ask\": true");
            }
            s.push('}');
        }
        stdout.push_str("], \"steps\": ");
        stdout.push_str(STEP_TEXT);
        stdout.push_str("}\n");
        return Some(out(stdout, 0));
    }
    if rows.is_empty() {
        return Some(out(super::say_text("promises: none open", terms), 0));
    }
    let open = rows.iter().filter(|r| r.closed.is_empty()).count();
    let overdue = rows.iter().filter(|r| r.overdue).count();
    let mut summary = format!("promises: {open} open");
    if overdue > 0 {
        summary.push_str(&format!(", {overdue} overdue"));
    }
    stdout.push_str(&super::say_text(&summary, terms));
    for r in &rows {
        let when = if r.due.is_empty() {
            String::new()
        } else {
            format!(" due {}{}", r.due, if r.overdue { " OVERDUE" } else { "" })
        };
        let state = if r.closed.is_empty() && r.ask {
            " waiting for an answer".to_owned()
        } else if r.closed.is_empty() {
            format!(" next: {}", r.next)
        } else {
            format!(" [{}]", r.closed)
        };
        let url = if r.url.is_empty() {
            String::new()
        } else {
            format!(" {}", r.url)
        };
        let what = if show && !r.title.is_empty() {
            r.title.as_str()
        } else {
            "(text hidden)"
        };
        let to = if show && !r.to.is_empty() {
            format!(" to {}", r.to)
        } else {
            String::new()
        };
        let line = format!("- {}{when}: {what}{to}{state}{url}", r.name);
        stdout.push_str(&super::say_text(&line, terms));
    }
    Some(out(stdout, 0))
}

// ---------- day pm-sent ----------

pub(crate) fn save_pm_projects(
    root: &std::path::Path,
    every: &serde_json::Value,
    added: &[String],
) -> careerbrew_projects::Result<()> {
    let data = careerbrew_projects::projects::file_value(root, every, added)?;
    let text = crate::pyyaml::safe_dump(&data)
        .ok_or_else(|| careerbrew_projects::ProjectError::value("unsupported project record"))?;
    let context = careerbrew_vault::transfer::Context::from_env()?;
    context
        .store()
        .write_text(&root.join("work/projects.yaml"), &text)?;
    Ok(())
}

/// Check the input and store before the first lock. Once the sent-day
/// transaction starts, an error ends this invocation without a retry.
fn pm_sent(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_vault::atomic::StoreError;
    let root = ctx.root.as_path();
    let context = store_of()?;
    let store = context.store();
    // The clock reader can create a key. Never replace a missing key for
    // encrypted settings while deciding whether to serve the command.
    if store.encryption_enabled() {
        store.read_bytes(&root.join("settings.yaml"), false).ok()?;
    }
    pin_clock(root)?;
    let day = match args.text("day") {
        // Python takes any text; only the plain form is served (it is
        // part of a file name).
        Some(text) if day_form(text) => text.to_owned(),
        Some(_) => return None,
        None => careerbrew_workday::today().to_string(),
    };
    let file = args.text("file")?;
    if file.is_empty() {
        return None;
    }
    if crate::events::expand_user(file, Some("/".into())).is_none() {
        if crate::events::own_shorthand(file) {
            return None;
        }
        return blame("uses another account’s home shorthand");
    }
    let file = crate::events::expand_user(file, std::env::var("HOME").ok())?;
    // `Path.read_text(encoding="utf-8")`: a read or decode error is
    // Python's to report.
    let bytes = std::fs::read(file).ok()?;
    let body = String::from_utf8(bytes).ok()?;
    let shown = match store.read_json(
        &root.join(careerbrew_day::pm_learn::shown_relative(&day)),
        Canon::Map(Vec::new()),
        false,
    ) {
        Ok(shown) => shown,
        Err(StoreError::Vault | StoreError::NoKey) => return None,
        Err(_) => return Some(pm_recovery()),
    };
    if truthy(Some(&shown))? {
        use careerbrew_day::{pm_learn, promises::WithWriter};
        let fields = map_or_empty(Some(&shown))?;
        plain_keys(fields)?;
        for key in ["raw", "shown"] {
            stored_text(lookup(fields, key).ok()?)?;
        }
        if careerbrew_day::iso_day(&day).is_err() || day.starts_with("0000") {
            return None;
        }
        let path = root.join("work/projects.yaml");
        if path.exists() {
            let initial = super::rust16::projects_load(&store, &path)?;
            if !super::rust16::plain_canon(&Canon::Map(initial)) {
                return None;
            }
        }
        let body = body.replace("\r\n", "\n").replace('\r', "\n");
        // Manual saves can clear receipts and update promises before
        // learning reads the history or looks up a sent message in the feed.
        let check_records = || -> Result<(), StoreError> {
            use careerbrew_feed::feed;
            let sent = root.join(pm_learn::sent_relative(&day));
            store.read_text(&sent, None, false)?;
            for relative in [
                pm_learn::receipt_relative(&day).as_str(),
                pm_learn::outcome_relative(&day).as_str(),
                pm_learn::RESETS,
            ] {
                let value = store.read_json(&root.join(relative), Canon::Map(Vec::new()), false)?;
                if !matches!(value, Canon::Map(_)) {
                    return Err(StoreError::Codec("json"));
                }
            }
            let history = store.read_jsonl(&root.join(pm_learn::HISTORY), false)?;
            if history.iter().any(|row| !matches!(row, Canon::Map(_))) {
                return Err(StoreError::Codec("jsonl"));
            }
            for relative in ["work/sources.yaml", "work/connectors.yaml"] {
                store.read_bytes(&root.join(relative), false)?;
            }
            for path in [feed::events_path(root), feed::originals_path(root)] {
                store.read_bytes(&path, false)?;
            }
            Ok(())
        };
        match check_records() {
            Ok(()) => {}
            Err(StoreError::Vault | StoreError::NoKey) => return None,
            Err(_) => return Some(pm_recovery()),
        }
        store.prepare_write_key().ok()?;
        let writer = WithWriter(save_pm_projects);
        let result = pm_learn::with_sent_lock(root, &day, || {
            if check_records().is_err() {
                return Ok(None);
            }
            pm_learn::save_sent_locked(root, &day, &body, None, &writer)?;
            pm_learn::learn_sent_locked(root, &day, &writer).map(Some)
        });
        return Some(match result {
            Ok(Some(true)) => out(format!("learned from the sent update for {day}\n"), 0),
            Ok(Some(false)) => out(format!("the sent update is already learned for {day}\n"), 0),
            Ok(None) => pm_recovery(),
            Err(_) => out(
                "error: could not record the sent update (breaks US-59)\n".into(),
                1,
            ),
        });
    }
    // `paths.sub` makes the day folder (no file) before the read.
    std::fs::create_dir_all(root.join("day")).ok()?;
    Some(out(
        format!("no draft was shown for {day}: show the PM update first (Day log in the web app, or `careerbrew day send` without --yes)\n"),
        0,
    ))
}

fn pm_recovery() -> Outcome {
    out(
        "error: saved PM update records cannot be read. Restore the PM draft, receipt, or edit history from a readable backup and retry `careerbrew day pm-sent` with the text you sent.\n".into(),
        2,
    )
}

// ---------- work promise outcomes / stats / accept ----------

/// `projects.records()` as (name, record) pairs, or None for a shape
/// Python would read differently or fail on.
fn records(root: &std::path::Path) -> Option<Vec<(String, Canon)>> {
    let context = store_of()?;
    let data = context
        .store()
        .read_yaml(&root.join("work/projects.yaml"), Canon::Null, false)
        .ok()?;
    let projects: Vec<(Canon, Canon)> = match &data {
        Canon::Map(top) => {
            plain_keys(top)?;
            match lookup(top, "projects").ok()? {
                Some(Canon::Map(pairs)) => pairs.clone(),
                None => Vec::new(),
                Some(v) if !truthy(Some(v))? => Vec::new(),
                Some(_) => return None,
            }
        }
        other if !truthy(Some(other))? => Vec::new(),
        _ => return None,
    };
    plain_keys(&projects)?;
    projects
        .into_iter()
        .map(|(k, v)| match k {
            Canon::Str(name) => Some((name, v)),
            _ => None,
        })
        .collect()
}

/// `value or {}` that Python then calls `.get` on: a map, or empty for a
/// falsy value; None (refuse) for a truthy non-map or repeated keys.
fn map_or_empty(value: Option<&Canon>) -> Option<&[(Canon, Canon)]> {
    match value {
        Some(Canon::Map(pairs)) => {
            plain_keys(pairs)?;
            Some(pairs)
        }
        v if !truthy(v)? => Some(&[]),
        _ => None,
    }
}

fn is_str(value: Option<&Canon>, text: &str) -> bool {
    matches!(value, Some(Canon::Str(s)) if s == text)
}

/// `_safe_day(value)`: the value when it is a string that is exactly a
/// valid ISO day, else "". None refuses (year 0: chrono reads it, Python
/// does not).
fn safe_day(value: Option<&Canon>) -> Option<String> {
    let Some(Canon::Str(text)) = value else {
        return Some(String::new());
    };
    if !day_form(text) {
        return Some(String::new());
    }
    if text.starts_with("0000") {
        return None;
    }
    Some(match careerbrew_projects::date(text) {
        Ok(day) if day.to_string() == *text => text.clone(),
        _ => String::new(),
    })
}

struct PromiseOutcome {
    promise: String,
    id: String,
    state: String,
    due: String,
    review: Option<Review>,
}

struct Review {
    prior_state: &'static str,
    current_state: String,
    prior_due: String,
    current_due: String,
    resolutions: Vec<serde_json::Value>,
}

/// After creating a lock file, end the native invocation even if a later
/// receipt or output field cannot be read.
fn outcome_read(
    args: &Parsed,
    ctx: &Ctx,
    command: impl FnOnce(&Parsed, &Ctx, &std::cell::Cell<bool>) -> Option<Outcome>,
) -> Option<Outcome> {
    let created = std::cell::Cell::new(false);
    command(args, ctx, &created).or_else(|| {
        created.get().then(|| {
            out(
                "error: could not read the saved promise outcome (breaks US-99)\n".into(),
                2,
            )
        })
    })
}

fn revision_with_locks(
    root: &std::path::Path,
    day: &str,
    created: &std::cell::Cell<bool>,
) -> Option<String> {
    let sent = root.join(format!("day/.pm-sent-{day}.lock"));
    let feed = root.join("work/feed/.lock");
    if [&sent, &feed]
        .iter()
        .any(|path| !super::record_state::usable(root, path))
    {
        return None;
    }
    if [&sent, &feed]
        .iter()
        .any(|path| super::rust24::absent(path))
    {
        created.set(true);
    }
    let _sent = careerbrew_vault::lock::acquire_exact(&sent).ok()?;
    let _feed = careerbrew_vault::lock::acquire_exact(&feed).ok()?;
    careerbrew_day::pm_learn::outcome_revision_cli_locked(root, day, || created.set(true)).ok()
}

/// One invocation shares one committed revision per source day. Never
/// reuse a revision after the command returns, even in the same process.
fn outcomes_of(
    root: &std::path::Path,
    every: &[(String, Canon)],
    created: &std::cell::Cell<bool>,
) -> Option<Vec<PromiseOutcome>> {
    use std::collections::btree_map::Entry;
    let mut revisions = std::collections::BTreeMap::<String, String>::new();
    let mut current = |day: &str| -> Option<String> {
        let slot = revisions.entry(day.to_owned());
        Some(match slot {
            Entry::Occupied(entry) => entry.get().clone(),
            Entry::Vacant(entry) => {
                let revision = revision_with_locks(root, day, created)?;
                entry.insert(revision).clone()
            }
        })
    };
    let mut rows = Vec::new();
    for (name, row) in every {
        let Canon::Map(row) = row else {
            return None;
        };
        plain_keys(row)?;
        let get = |key: &str| lookup(row, key).ok().flatten();
        let promise = map_or_empty(get("promise"))?;
        let pget = |key: &str| lookup(promise, key).ok().flatten();
        if truthy(pget("ask"))? {
            continue;
        }
        let observed = map_or_empty(pget("pm_observation"))?;
        let decision = map_or_empty(pget("pm_decision"))?;
        let dget = |key: &str| lookup(decision, key).ok().flatten();
        let decision_day = safe_day(dget("day"))?;
        let revision = if decision_day.is_empty() {
            String::new()
        } else {
            current(&decision_day)?
        };
        let review = !decision.is_empty()
            && (decision_day.is_empty() || !is_str(dget("revision"), &revision));
        if review {
            let resolutions = if revision.is_empty() {
                Vec::new()
            } else {
                careerbrew_day::promises::review(root, name, &decision_day, None).ok()?
            };
            let state = dget("state");
            let prior_state = if is_str(state, "done") {
                "done"
            } else if is_str(state, "moved") {
                "moved"
            } else {
                "unknown"
            };
            let closed = pget("closed");
            let current_state = if is_str(closed, "done") || is_str(closed, "dropped") {
                string_of(closed)?
            } else if truthy(get("archived_at"))? {
                "archived".to_owned()
            } else {
                "open".to_owned()
            };
            rows.push(PromiseOutcome {
                promise: name.clone(),
                id: String::new(),
                state: "decision-needs-review".into(),
                due: String::new(),
                review: Some(Review {
                    prior_state,
                    current_state,
                    resolutions,
                    prior_due: if prior_state == "moved" {
                        safe_day(dget("due"))?
                    } else {
                        String::new()
                    },
                    current_due: safe_day(pget("due"))?,
                }),
            });
            continue;
        }
        let oget = |key: &str| lookup(observed, key).ok().flatten();
        let day = safe_day(oget("day"))?;
        if day.is_empty() || truthy(get("archived_at"))? {
            continue;
        }
        let revision = current(&day)?;
        if revision.is_empty()
            || !is_str(oget("revision"), &revision)
            || is_str(dget("revision"), &revision)
        {
            continue;
        }
        let (Some(Canon::Str(state)), Some(Canon::Str(due))) = (oget("state"), oget("due")) else {
            return None;
        };
        let id = match state.as_str() {
            "done" | "moved" => {
                let digest = careerbrew_vault::helpers::digest(&[
                    Canon::Str(name.clone()),
                    get("promise")?.clone(),
                ])
                .ok()?;
                format!("pm-outcome-{digest}")
            }
            "ambiguous" | "not-mentioned" => String::new(),
            _ => return None,
        };
        rows.push(PromiseOutcome {
            promise: name.clone(),
            id,
            state: state.clone(),
            due: due.clone(),
            review: None,
        });
    }
    rows.sort_by(|a, b| a.promise.cmp(&b.promise));
    Some(rows)
}

fn outcomes_cmd(args: &Parsed, ctx: &Ctx, created: &std::cell::Cell<bool>) -> Option<Outcome> {
    let every = records(ctx.root.as_path())?;
    let rows = outcomes_of(&ctx.root, &every, created)?;
    let mut s = String::new();
    if args.flag("json") {
        s.push_str("{\"outcomes\": [");
        for (i, r) in rows.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push_str("{\"id\": ");
            crate::render::py_string(&r.id, &mut s);
            s.push_str(", \"promise\": ");
            crate::render::py_string(&r.promise, &mut s);
            s.push_str(", \"state\": ");
            crate::render::py_string(&r.state, &mut s);
            s.push_str(", \"due\": ");
            crate::render::py_string(&r.due, &mut s);
            let Some(r) = &r.review else {
                s.push('}');
                continue;
            };
            s.push_str(", \"prior_state\": ");
            crate::render::py_string(r.prior_state, &mut s);
            s.push_str(", \"current_state\": ");
            crate::render::py_string(&r.current_state, &mut s);
            s.push_str(", \"prior_due\": ");
            crate::render::py_string(&r.prior_due, &mut s);
            s.push_str(", \"current_due\": ");
            crate::render::py_string(&r.current_due, &mut s);
            s.push_str(", \"resolutions\": [");
            for (i, option) in r.resolutions.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push('{');
                for (index, key) in ["choice", "id", "due", "separate_due", "separate_existing"]
                    .iter()
                    .enumerate()
                {
                    if index > 0 {
                        s.push_str(", ");
                    }
                    crate::render::py_string(key, &mut s);
                    s.push_str(": ");
                    s.push_str(&option[*key].to_string());
                }
                s.push('}');
            }
            s.push_str("]}");
        }
        s.push_str("]}\n");
        return Some(out(s, 0));
    }
    s.push_str(&format!("PM promise outcomes: {}\n", rows.len()));
    for r in &rows {
        s.push_str(&format!("  {} {}", r.promise, r.state));
        if !r.id.is_empty() {
            s.push(' ');
            s.push_str(&r.id);
        }
        s.push('\n');
        let Some(r) = &r.review else { continue };
        let due = |d: &str| {
            if d.is_empty() {
                String::new()
            } else {
                format!(" due {d}")
            }
        };
        s.push_str(&format!(
            "    prior: {}{}; current: {}{}\n",
            r.prior_state,
            due(&r.prior_due),
            r.current_state,
            due(&r.current_due)
        ));
        for option in &r.resolutions {
            let choice = option["choice"].as_str()?;
            let id = option["id"].as_str()?;
            s.push_str(&format!("    {choice}{}", due(option["due"].as_str()?)));
            let separate = option["separate_due"].as_str()?;
            if !separate.is_empty() {
                let verb = if option["separate_existing"] == true {
                    "keep"
                } else {
                    "create"
                };
                s.push_str(&format!("; {verb} a separate promise due {separate}"));
            }
            s.push_str(&format!(": {id}\n"));
        }
    }
    Some(out(s, 0))
}

fn two(b: &[u8]) -> Option<u32> {
    if b.len() == 2 && b.iter().all(u8::is_ascii_digit) {
        Some(u32::from(b[0] - b'0') * 10 + u32::from(b[1] - b'0'))
    } else {
        None
    }
}

/// A day as its number of days since 1970-01-01.
fn ordinal_of(text: &str) -> Option<i64> {
    let epoch = careerbrew_projects::date("1970-01-01").ok()?;
    let day = careerbrew_projects::date(text).ok()?;
    Some((day - epoch).num_days())
}

/// `date.fromisoformat(text)` as a day number. Some(Err) is Python's
/// ValueError (the plain form but no real day, or ""); None refuses (a
/// form Python may read another way).
fn plain_day(text: &str) -> Option<Result<i64, ()>> {
    if text.is_empty() {
        return Some(Err(()));
    }
    if !day_form(text) || text.starts_with("0000") {
        return None;
    }
    Some(ordinal_of(text).ok_or(()))
}

/// `datetime.fromisoformat(text)` turned into a local day number (an aware
/// stamp through `astimezone(local_tz())`, a naive one as written).
/// Served forms: "", `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SS`, and that with
/// `Z` or `+HH:MM`. Everything else refuses.
fn stamp_day(text: &str, root: &std::path::Path) -> Option<Result<i64, ()>> {
    if text.len() <= 10 {
        return plain_day(text);
    }
    let b = text.as_bytes();
    if b.len() < 19 || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (h, m, sec) = (two(&b[11..13])?, two(&b[14..16])?, two(&b[17..19])?);
    if h > 23 || m > 59 || sec > 59 {
        return None;
    }
    let day = plain_day(&text[..10])?.ok()?;
    let rest = &b[19..];
    if rest.is_empty() {
        return Some(Ok(day));
    }
    let offset_ok = match rest {
        b"Z" => true,
        [sign, h1, h2, b':', m1, m2] if *sign == b'+' || *sign == b'-' => matches!(
            (two(&[*h1, *h2]), two(&[*m1, *m2])),
            (Some(oh), Some(om)) if oh < 24 && om < 60
        ),
        _ => false,
    };
    if !offset_ok {
        return None;
    }
    let at = careerbrew_tutor::parse_at(text).ok()?;
    let zone = careerbrew_tutor::local_zone(root);
    let epoch = careerbrew_projects::date("1970-01-01").ok()?;
    Some(Ok((at.with_timezone(&zone).date_naive() - epoch).num_days()))
}

/// `str(value)` fed to a date parser: absent or null spells "" or "None"
/// (a ValueError either way, so ""); only strings are read further.
fn stored_text(value: Option<&Canon>) -> Option<&str> {
    match value {
        None | Some(Canon::Null) => Some(""),
        Some(Canon::Str(text)) => Some(text),
        Some(_) => None,
    }
}

/// `promises.stats(days)` when `outcomes_of` serves.
fn stats_cmd(args: &Parsed, ctx: &Ctx, created: &std::cell::Cell<bool>) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let days = args.int("days")?;
    if !(1..=3660).contains(&days) {
        return Some(out(
            "error: promise stats needs --days between 1 and 3660 (breaks US-99)\n".to_owned(),
            2,
        ));
    }
    pin_clock(root)?;
    let today = ordinal_of(&careerbrew_workday::today().to_string())?;
    let start = today - (days - 1);
    let every = records(root)?;
    let outcomes = outcomes_of(root, &every, created)?;
    let states: std::collections::BTreeMap<_, _> = outcomes
        .iter()
        .map(|r| (&r.promise, r.state.as_str()))
        .collect();
    let mut not_mentioned = 0;
    let (mut made, mut on_time, mut late, mut moved, mut dropped) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut durations: Vec<i64> = Vec::new();
    for (name, row) in &every {
        // `outcomes_of` checked each record is a map with unique keys.
        let Canon::Map(row) = row else {
            return None;
        };
        let get = |key: &str| lookup(row, key).ok().flatten();
        if !is_str(get("kind"), "promise") {
            continue;
        }
        let promise = map_or_empty(get("promise"))?;
        let pget = |key: &str| lookup(promise, key).ok().flatten();
        let Ok(made_day) = stamp_day(stored_text(pget("made_at"))?, root)? else {
            continue;
        };
        if truthy(pget("ask"))? {
            continue;
        }
        if !(start <= made_day && made_day <= today) || truthy(pget("pm_removed"))? {
            continue;
        }
        let state = states.get(name).copied();
        let is_invalid = state == Some("decision-needs-review");
        if state == Some("not-mentioned") {
            not_mentioned += 1;
        }
        made += 1;
        if truthy(pget("pm_moved"))? && !is_invalid {
            moved += 1;
        }
        let archived = truthy(get("archived_at"))?;
        if is_str(pget("closed"), "dropped") && archived {
            dropped += 1;
        }
        if is_str(pget("closed"), "done") && archived && !is_invalid {
            let decision = map_or_empty(pget("pm_decision"))?;
            let kept = if truthy(pget("manual_kept_day"))? {
                plain_day(stored_text(pget("manual_kept_day"))?)?
            } else if is_str(lookup(decision, "state").ok()?, "done") {
                plain_day(stored_text(lookup(decision, "day").ok()?)?)?
            } else {
                stamp_day(stored_text(get("archived_at"))?, root)?
            };
            let Ok(kept) = kept else {
                continue;
            };
            if !(made_day <= kept && kept <= today) {
                continue;
            }
            durations.push(kept - made_day);
            let due = match lookup(promise, "original_due").ok()? {
                Some(value) => stored_text(Some(value))?,
                None => stored_text(pget("due"))?,
            };
            let Ok(due) = plain_day(due)? else {
                continue;
            };
            if kept <= due {
                on_time += 1;
            } else {
                late += 1;
            }
        }
    }
    durations.sort_unstable();
    let median = match durations.len() {
        0 => None,
        n if n % 2 == 1 => Some(durations[n / 2].to_string()),
        n => {
            let sum = durations[n / 2 - 1] + durations[n / 2];
            Some(format!("{}.{}", sum / 2, if sum % 2 == 0 { 0 } else { 5 }))
        }
    };
    let counts = [
        ("made", made),
        ("kept_on_time", on_time),
        ("kept_late", late),
        ("moved", moved),
        ("dropped", dropped),
        ("not_mentioned", not_mentioned),
    ];
    let mut s = String::new();
    if args.flag("json") {
        s.push('{');
        for (key, value) in counts {
            s.push_str(&format!("\"{key}\": {value}, "));
        }
        s.push_str(&format!(
            "\"median_days_to_keep\": {}}}\n",
            median.as_deref().unwrap_or("null")
        ));
    } else {
        for (key, value) in counts {
            s.push_str(&format!("{key}: {value}\n"));
        }
        s.push_str(&format!(
            "median_days_to_keep: {}\n",
            median.as_deref().unwrap_or("unknown")
        ));
    }
    Some(out(s, 0))
}

/// With --yes, both file descriptors must be real terminals. The console
/// passes them through for this action. The display flag is not authority.
fn accept_cmd(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use super::rust16::{ckey, projects_load, pset, utc_stamp};
    use std::io::IsTerminal;
    let typed = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !args.flag("yes") || !(ctx.owner_in_web_app() || typed) {
        return Some(out(
            "PM promise acceptance needs owner confirmation\n".into(),
            2,
        ));
    }
    let proposal = args.text("proposal_id")?;
    let stale = || {
        out(
            "error: PM promise proposal is no longer current (breaks US-99)\n".into(),
            2,
        )
    };
    pin_clock(&ctx.root)?;
    let context = store_of()?;
    let store = context.store();
    let path = ctx.root.join("work/projects.yaml");
    let initial = projects_load(&store, &path)?;
    if proposal.starts_with("pm-resolution-") {
        if !super::rust16::plain_canon(&Canon::Map(initial)) {
            return None;
        }
        return Some(
            match careerbrew_day::promises::accept_with(&ctx.root, proposal, save_pm_projects) {
                Ok(()) => out("PM promise outcome accepted\n".into(), 0),
                Err(error) if error.message == "PM promise proposal is no longer current" => {
                    stale()
                }
                Err(_) => out(
                    "error: could not resolve the promise (breaks US-99)\n".into(),
                    1,
                ),
            },
        );
    }
    for (name, record) in &initial {
        let Canon::Map(row) = record else {
            return None;
        };
        plain_keys(row)?;
        let Some(promise) = lookup(row, "promise").ok()? else {
            continue;
        };
        let stored = map_or_empty(Some(promise))?;
        let obs = map_or_empty(lookup(stored, "pm_observation").ok()?)?;
        if obs.is_empty() {
            continue;
        }
        let digest = careerbrew_vault::helpers::digest(&[name.clone(), promise.clone()]).ok()?;
        if proposal != format!("pm-outcome-{digest}") {
            continue;
        }
        let day = safe_day(lookup(obs, "day").ok()?)?;
        if day.is_empty() {
            return Some(stale());
        }
        let sent_lock = ctx.root.join(format!("day/.pm-sent-{day}.lock"));
        let feed_lock = ctx.root.join("work/feed/.lock");
        if [&sent_lock, &feed_lock]
            .iter()
            .any(|lock| !super::record_state::usable(&ctx.root, lock))
        {
            return None;
        }
        let apply = || -> Option<Outcome> {
            let _sent = careerbrew_vault::lock::acquire_exact(&sent_lock).ok()?;
            let _feed = careerbrew_vault::lock::acquire_exact(&feed_lock).ok()?;
            let revision =
                careerbrew_day::pm_learn::outcome_revision_cli_locked(&ctx.root, &day, || {})
                    .ok()?;
            if revision.is_empty() {
                return Some(stale());
            }
            let result = careerbrew_vault::lock::with_lock(&path, || {
                let mut updated = projects_load(&store, &path)?;
                let Some(index) = updated.iter().position(|(candidate, _)| candidate == name)
                else {
                    return Some(stale());
                };
                let Canon::Map(current) = &updated[index].1 else {
                    return None;
                };
                if lookup(current, "promise").ok()? != Some(promise) {
                    return Some(stale());
                }
                let decision = map_or_empty(lookup(stored, "pm_decision").ok()?)?;
                let state = stored_text(lookup(obs, "state").ok()?)?.to_owned();
                if !is_str(lookup(obs, "revision").ok()?, &revision)
                    || is_str(lookup(decision, "revision").ok()?, &revision)
                    || truthy(lookup(current, "archived_at").ok()?)?
                    || !matches!(state.as_str(), "done" | "moved")
                {
                    return Some(stale());
                }
                let due = lookup(obs, "due").ok()??.clone();
                let Canon::Map(row) = &mut updated[index].1 else {
                    return None;
                };
                let mut fields = stored.to_vec();
                let stamp = utc_stamp();
                let accepted = Canon::Map(vec![
                    (ckey("revision"), ckey(&revision)),
                    (ckey("state"), ckey(&state)),
                    (ckey("day"), ckey(&day)),
                    (ckey("due"), due.clone()),
                    (ckey("accepted_at"), ckey(&stamp)),
                ]);
                pset(&mut fields, "pm_decision", accepted);
                if state == "moved" {
                    if lookup(&fields, "original_due").ok()?.is_none() {
                        let original = lookup(&fields, "due").ok()??.clone();
                        pset(&mut fields, "original_due", original);
                    }
                    pset(&mut fields, "due", due);
                    pset(&mut fields, "pm_moved", Canon::Bool(true));
                } else {
                    pset(&mut fields, "closed", ckey("done"));
                    pset(row, "archived_at", ckey(&stamp));
                }
                pset(row, "promise", Canon::Map(fields));
                let text = crate::pyyaml::safe_dump(&Canon::Map(vec![(
                    ckey("projects"),
                    Canon::Map(updated),
                )]))?;
                store.write_text(&path, &text).ok()?;
                Some(out("PM promise outcome accepted\n".into(), 0))
            });
            result.ok().flatten()
        };
        return Some(apply().unwrap_or_else(|| {
            out(
                "error: could not save the promise (breaks US-99)\n".into(),
                1,
            )
        }));
    }
    Some(stale())
}
// ---------- wave 10: learn answer, start, tour add, replay errors ----------

/// Wave 10 (`src/careerbrew/learn/`): `learn answer` for a pretest (no
/// spaced-review card is touched), `learn start` with fetched-text sources
/// only (a repo source asks git), `learn tour add`, and the replay commands'
/// errors before any git call (no staged repo, no replay task).
///
/// Read existing records through the vault before any write. A missing
/// key for an existing record must not trigger creation of a new key.
mod learnw {
    use super::super::rust16::pin_clock;
    use super::super::{said, say_text, Ctx, Said};
    use super::{odd_breaks, Canon};
    use crate::args::{Parsed, Value as Arg};
    use crate::{events, Outcome};
    use careerbrew_learn::project as lp;
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Component, Path, PathBuf};

    const BLOOM: &[&str] = &[
        "remember",
        "understand",
        "apply",
        "analyze",
        "evaluate",
        "create",
    ];
    const RESULTS: &[&str] = &["correct", "partial", "wrong", "dontknow"];
    const CONFIDENCE: &[&str] = &["low", "medium", "high"];
    const MODES: &[&str] = &[
        "pretest", "teach", "quiz", "recall", "review", "retest", "task",
    ];
    const KINDS: &[&str] = &["mcq", "open", "task"];

    pub(super) fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        if !ctx.root.is_absolute() {
            return None;
        }
        // Python prints each text through `privacy.redact` (`say`). The
        // terms are read first, so a refusal here comes before any write.
        let terms = ctx.say_terms()?;
        let outcome = match name {
            "learn.answer" => answer(args, ctx)?,
            // Its two texts are redacted inside, after its writes.
            "learn.start" => match start(args, ctx, &terms)? {
                started if started.code == 0 => return Some(started),
                failed => failed,
            },
            "learn.tour.add" => tour_add(args, ctx)?,
            // Each line is one text, redacted inside.
            "learn.replay.list" | "learn.replay.start" | "learn.replay.check" => {
                match replay_step(name, args, ctx, &terms)? {
                    failed if failed.code == 2 => failed,
                    ran => return Some(ran),
                }
            }
            _ => return None,
        };
        // One `say` text: a note after a write, or an `error:` line.
        said(outcome, &terms, Said::One)
    }

    fn done(stdout: String) -> Option<Outcome> {
        Some(Outcome {
            stdout,
            stderr: String::new(),
            code: 0,
            emit_event: true,
        })
    }

    enum F<'a> {
        S(&'a str),
        I(i64),
    }

    /// Appends one row as `events.emit` writes it: `ts`, `v`, `event` and
    /// the fields, keys sorted, Python's `json.dumps` spelling.
    fn emit(ctx: &Ctx, event: &str, fields: &[(&str, F)]) {
        if !ctx.env.caps.events_on {
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let stamp = events::stamp(secs);
        let mut rows: Vec<(&str, String)> = Vec::new();
        let quote = |text: &str| {
            let mut out = String::new();
            crate::render::py_string(text, &mut out);
            out
        };
        rows.push(("event", quote(event)));
        rows.push(("ts", quote(&stamp)));
        rows.push(("v", quote(events::version())));
        for (key, value) in fields {
            rows.push((
                key,
                match value {
                    F::S(text) => quote(text),
                    F::I(n) => n.to_string(),
                },
            ));
        }
        rows.sort_by(|a, b| a.0.cmp(b.0));
        let mut line = String::from("{");
        for (i, (key, value)) in rows.iter().enumerate() {
            if i > 0 {
                line.push_str(", ");
            }
            line.push_str(&quote(key));
            line.push_str(": ");
            line.push_str(value);
        }
        line.push_str("}\n");
        let logs = ctx.root.join("logs");
        if std::fs::create_dir_all(&logs).is_err() {
            return;
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("events.jsonl"))
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    /// `cli.main` on a caught error: a `cli.error` row, `error: <message>`,
    /// exit 2, and no `cli.run` row.
    fn fail(ctx: &Ctx, command: &str, class: &str, message: &str) -> Option<Outcome> {
        emit(
            ctx,
            "cli.error",
            &[
                ("command", F::S(command)),
                ("error", F::S(class)),
                ("via", F::S(ctx.env.caps.via)),
            ],
        );
        Some(Outcome {
            stdout: format!("error: {message}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        })
    }

    /// `paths.data_root()` and `paths.sub`: the root (mode 0700), then each
    /// folder.
    fn touch_dirs(root: &Path, dirs: &[PathBuf]) -> Option<()> {
        std::fs::create_dir_all(root).ok()?;
        let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700));
        for dir in dirs {
            std::fs::create_dir_all(dir).ok()?;
        }
        Some(())
    }

    /// True when every part of `root/parts` is absent or a plain folder.
    fn dirs_ok(root: &Path, parts: &[&str]) -> bool {
        let mut at = root.to_path_buf();
        for part in parts {
            at = at.join(part);
            if let Ok(meta) = std::fs::symlink_metadata(&at) {
                if !meta.is_dir() {
                    return false;
                }
            }
        }
        true
    }

    fn context() -> Option<careerbrew_vault::transfer::Context> {
        careerbrew_vault::transfer::Context::from_env().ok()
    }

    /// A string `str.strip` and `str::trim` read the same way and that the
    /// JSON and YAML readers of both sides read alike: no control character
    /// but `\n` and `\t`, no BOM.
    fn plain_text(text: &str) -> bool {
        !text
            .chars()
            .any(|c| (c < ' ' && c != '\n' && c != '\t') || c == '\u{7f}' || c == '\u{feff}')
    }

    /// No float (its spelling could part), every string plain, every map
    /// with unique string keys.
    fn tidy(value: &Canon) -> bool {
        match value {
            Canon::Float(_) => false,
            Canon::Str(text) => plain_text(text),
            Canon::List(items) => items.iter().all(tidy),
            Canon::Map(pairs) => {
                let mut seen: Vec<&str> = Vec::new();
                for (k, v) in pairs {
                    let Canon::Str(key) = k else {
                        return false;
                    };
                    if seen.contains(&key.as_str()) || !plain_text(key) || !tidy(v) {
                        return false;
                    }
                    seen.push(key);
                }
                true
            }
            _ => true,
        }
    }

    fn pairs(value: &Canon) -> Option<&[(Canon, Canon)]> {
        match value {
            Canon::Map(pairs) => Some(pairs),
            _ => None,
        }
    }

    fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
        pairs
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
            .map(|(_, v)| v)
    }

    fn s(text: &str) -> Canon {
        Canon::Str(text.to_owned())
    }

    /// Python falsiness of a JSON or YAML value.
    fn falsy(value: &Canon) -> bool {
        match value {
            Canon::Null => true,
            Canon::Bool(b) => !b,
            Canon::Int(n) => n.to_string() == "0",
            Canon::Float(f) => *f == 0.0,
            Canon::Str(t) | Canon::Date(t) | Canon::DateTime(t) => t.is_empty(),
            Canon::List(items) => items.is_empty(),
            Canon::Map(pairs) => pairs.is_empty(),
        }
    }

    /// `store.read_json(path, {}) or {}` as a map (empty when missing or
    /// falsy); None for any other shape or a read error.
    fn read_map(path: &Path) -> Option<Vec<(Canon, Canon)>> {
        let value = context()?
            .store()
            .read_json(path, Canon::Null, false)
            .ok()?;
        if !tidy(&value) {
            return None;
        }
        if falsy(&value) {
            return Some(Vec::new());
        }
        pairs(&value).map(<[_]>::to_vec)
    }

    /// The project's manifest sources (`_manifest(project).get("sources",
    /// [])`): maps with a string `kind`.
    fn manifest_sources(manifest: &[(Canon, Canon)]) -> Option<Vec<&[(Canon, Canon)]>> {
        let mut out = Vec::new();
        match get(manifest, "sources") {
            None => {}
            Some(Canon::List(items)) => {
                for item in items {
                    let p = pairs(item)?;
                    if !matches!(get(p, "kind"), Some(Canon::Str(_))) {
                        return None;
                    }
                    out.push(p);
                }
            }
            Some(_) => return None,
        }
        Some(out)
    }

    /// `lp.concepts(project)`: a list of maps, each with a string `id`.
    fn concept_rows(folder: &Path) -> Option<Vec<Vec<(Canon, Canon)>>> {
        let doc = context()?
            .store()
            .read_yaml(&folder.join("concepts.yaml"), Canon::Null, false)
            .ok()?;
        if !tidy(&doc) {
            return None;
        }
        let items = match &doc {
            Canon::Null => return Some(Vec::new()),
            Canon::Map(p) if p.is_empty() => return Some(Vec::new()),
            Canon::Map(p) => match get(p, "concepts") {
                None => return Some(Vec::new()),
                Some(Canon::List(items)) => items,
                Some(_) => return None,
            },
            _ => return None,
        };
        let mut out = Vec::new();
        for item in items {
            let p = pairs(item)?;
            if !matches!(get(p, "id"), Some(Canon::Str(_))) {
                return None;
            }
            out.push(p.to_vec());
        }
        Some(out)
    }

    fn str_of<'a>(p: &'a [(Canon, Canon)], key: &str) -> Option<&'a str> {
        match get(p, key) {
            Some(Canon::Str(text)) => Some(text),
            _ => None,
        }
    }

    /// `calendar.now_utc()` with the pin read as Python reads it, then the
    /// environment put back: the stamp, and the stamps one and seven days
    /// later (`isoformat(timespec="seconds")` in UTC).
    fn stamps(root: &Path) -> Option<[String; 3]> {
        let pin = careerbrew_vault::clock::read().ok();
        let ok = pin_clock(root).is_some();
        let at = careerbrew_learn::now();
        match &pin {
            Some(value) => std::env::set_var("CAREERBREW_NOW", value),
            None => std::env::remove_var("CAREERBREW_NOW"),
        }
        if !ok {
            return None;
        }
        let day = careerbrew_learn::parse_at("2026-01-02T00:00:00+00:00").ok()?
            - careerbrew_learn::parse_at("2026-01-01T00:00:00+00:00").ok()?;
        Some([
            careerbrew_learn::stamp_at(at),
            careerbrew_learn::stamp_at(at + day),
            careerbrew_learn::stamp_at(at + day * 7),
        ])
    }

    /// Path text Python's `pathlib` keeps as is: no empty, `.` or `..` part,
    /// no trailing slash.
    fn plain_path(text: &str) -> bool {
        let body = text.strip_prefix('/').unwrap_or(text);
        !body.is_empty()
            && !text.starts_with('~')
            && body
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
            && Path::new(text)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::RootDir))
    }

    // ---------- learn answer (pretest) ----------

    /// `_counts` then `_mastered` over one concept's rows, each
    /// `[mode, result, confidence, level]`; None where `BLOOM.index` raises.
    fn mastered(rows: &[[&str; 4]]) -> Option<bool> {
        let last_miss = rows.iter().rposition(|r| {
            matches!(r[0], "retest" | "review") && matches!(r[1], "wrong" | "dontknow")
        });
        let tail = match last_miss {
            Some(i) => &rows[i + 1..],
            None => rows,
        };
        let good: Vec<&[&str; 4]> = tail
            .iter()
            .filter(|r| r[0] != "pretest" && r[1] == "correct" && r[2] != "low")
            .collect();
        let mut high = false;
        for r in &good {
            let at = BLOOM.iter().position(|b| *b == r[3])?;
            high |= at >= 2;
        }
        Some(good.len() >= 2 && high)
    }

    /// `learn answer ... --mode pretest`: the model and log writes, no card.
    fn answer(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let project = args.text("project")?;
        let concept = args.text("concept")?;
        let result = args.text("result")?;
        let confidence = args.text("confidence")?;
        let level = args.text("level")?;
        let mode = args.text("mode")?;
        let kind = args.text("kind")?;
        if !RESULTS.contains(&result)
            || !CONFIDENCE.contains(&confidence)
            || !BLOOM.contains(&level)
            || !MODES.contains(&mode)
            || !KINDS.contains(&kind)
        {
            return None;
        }
        let seconds = match args.get("seconds") {
            Arg::Missing => Canon::Null,
            Arg::Int(n) => Canon::Int((*n).into()),
            _ => return None,
        };
        if !plain_text(project) || !plain_text(concept) {
            return None;
        }
        let root = ctx.root.as_path();
        let slug = lp::slug(project);
        if !dirs_ok(root, &["learn", &slug]) {
            return None;
        }
        let folder = root.join("learn").join(&slug);
        for path in ["model.json", "srs/card-state.json"] {
            if mode == "pretest" && path.starts_with("srs") {
                continue;
            }
            if folder.join(path).is_symlink() {
                return fail(
                    ctx,
                    "learn.answer",
                    "oserror",
                    &format!("check the link at {path}"),
                );
            }
        }
        // A pretest writes the model: hold the project lock from the first
        // read to the last write (#3142). A graded answer takes it itself, in
        // `answer_with`. The first read makes no folder for a refused project.
        let _project = if mode == "pretest" {
            concept_rows(&folder)?;
            let Ok(lock) = careerbrew_vault::lock::acquire_parent(&folder.join("model.json"))
            else {
                return fail(ctx, "learn.answer", "oserror", "could not save the answer");
            };
            Some(lock)
        } else {
            None
        };
        let concepts = concept_rows(&folder)?;
        // `{c["id"]: c for c in ...}`: the last row with that id wins.
        let row = concepts
            .iter()
            .rev()
            .find(|c| str_of(c, "id") == Some(concept));
        let Some(row) = row else {
            touch_dirs(root, std::slice::from_ref(&folder))?;
            return fail(
                ctx,
                "learn.answer",
                "keyerror",
                // `str(KeyError)` is the message's repr.
                &careerbrew_policy::approvals::py_repr(&format!(
                    "unknown concept {concept} in {project}; see `careerbrew learn status {project}`"
                )),
            );
        };
        let section = str_of(row, "section")?.to_owned();
        let subject =
            lp::subject(&serde_json::json!({"title":str_of(row, "title").unwrap_or_default()}));
        let model_path = folder.join("model.json");
        let mut model = read_map(&model_path)?;
        if mode == "pretest" && get(&model, lp::PENDING_ANSWER).is_some() {
            return fail(
                ctx,
                "learn.answer",
                "oserror",
                "retry the unfinished answer in model.json first",
            );
        }
        match get(&model, "retests") {
            None => model.push((s("retests"), Canon::Map(Vec::new()))),
            Some(Canon::Map(_)) => {}
            Some(_) => return None,
        }
        let log_path = folder.join("log.jsonl");
        let text = context()?
            .store()
            .read_text(&log_path, Some(""), false)
            .ok()??;
        if odd_breaks(&text) || !plain_text(&text) {
            return None;
        }
        let parsed: Vec<Canon> = text
            .split('\n')
            .filter(|line| !line.trim().is_empty())
            .map(|line| careerbrew_vault::json_yaml::json_read(line).ok())
            .collect::<Option<_>>()?;
        let mut rows: Vec<[&str; 4]> = Vec::new();
        for value in &parsed {
            let p = pairs(value)?;
            // `r["concept"]` reads every row.
            let this = get(p, "concept")?;
            if !tidy(value) {
                return None;
            }
            if matches!(this, Canon::Str(c) if c == concept)
                && str_of(p, "subject").is_none_or(|key| key == subject)
            {
                rows.push([
                    str_of(p, "mode")?,
                    str_of(p, "result")?,
                    str_of(p, "confidence")?,
                    str_of(p, "level")?,
                ]);
            }
        }
        // Every other mode also grades a spaced-review card (FSRS).
        if mode != "pretest" {
            let graded = Graded {
                project,
                concept,
                result,
                confidence,
                level,
                mode,
                kind,
                seconds: match seconds {
                    Canon::Int(n) => Some(i64::try_from(n).ok()?),
                    _ => None,
                },
            };
            touch_dirs(root, std::slice::from_ref(&folder))?;
            return graded_answer(ctx, &graded);
        }
        rows.push([mode, result, confidence, level]);
        let is_mastered = mastered(&rows)?;
        let [stamp, plus1, plus7] = stamps(root)?;
        if is_mastered {
            let (_, retests) = model
                .iter_mut()
                .find(|(k, _)| matches!(k, Canon::Str(n) if n == "retests"))?;
            let Canon::Map(retests) = retests else {
                return None;
            };
            if get(retests, concept).is_none() {
                let due = |kind: &str, at: &str| {
                    Canon::Map(vec![(s("kind"), s(kind)), (s("due"), s(at))])
                };
                retests.push((
                    s(concept),
                    Canon::List(vec![due("+1d", &plus1), due("+7d", &plus7)]),
                ));
            }
        }
        let new_row = Canon::Map(vec![
            (s("concept"), s(concept)),
            (s("section"), Canon::Str(section)),
            (s("subject"), Canon::Str(subject)),
            (s("result"), s(result)),
            (s("confidence"), s(confidence)),
            (s("level"), s(level)),
            (s("mode"), s(mode)),
            (s("kind"), s(kind)),
            (s("at"), Canon::Str(stamp)),
            (s("seconds"), seconds),
            (s("mastered"), Canon::Bool(is_mastered)),
        ]);
        let context = context()?;
        let store = context.store();
        store.prepare_write_key().ok()?;
        touch_dirs(root, std::slice::from_ref(&folder))?;
        if store.write_json(&model_path, &Canon::Map(model)).is_err()
            || store.append_jsonl(&log_path, &[new_row]).is_err()
        {
            return fail(ctx, "learn.answer", "oserror", "could not save the answer");
        }
        emit(ctx, "learn.answer", &[("status", F::S(result))]);
        let mut out = format!("{concept}: {result}");
        if is_mastered {
            out.push_str("; mastered (retests at +1 and +7 days)");
        }
        if confidence == "high" && result == "wrong" {
            out.push_str(" misconception: high confidence and wrong; drill it first");
        }
        out.push('\n');
        done(out)
    }

    // ---------- learn start (fetched-text sources) ----------

    /// `PurePath.suffix` of a plain file name.
    fn suffix(name: &str) -> &str {
        match name.rfind('.') {
            Some(i) if i > 0 && i < name.len() - 1 => &name[i..],
            _ => "",
        }
    }

    struct Spec {
        kind: &'static str,
        label: String,
        key: String,
        file: String,
        src: String,
        text: String,
        hash: String,
    }

    /// `Path(text).expanduser()` as text. None for `~name`, which Python
    /// reads from the password database.
    fn source_path(text: &str) -> Option<String> {
        let path = super::super::rust28b2_indie::py_path(text);
        let full = events::expand_user(&path, std::env::var("HOME").ok())?;
        Some(super::super::rust28b2_indie::py_path(&full))
    }

    /// The folder entry `path` names, with the folder's links resolved.
    fn entry(path: &Path) -> Option<PathBuf> {
        let folder = match path.parent()? {
            up if up.as_os_str().is_empty() => Path::new("."),
            up => up,
        };
        Some(std::fs::canonicalize(folder).ok()?.join(path.file_name()?))
    }

    /// Device, inode and link count of the file `path` names. A link is
    /// itself.
    fn identity(path: &Path) -> Option<(u64, u64, u64)> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some((meta.dev(), meta.ino(), meta.nlink()))
    }

    /// True when two names with these identities are one folder entry, so
    /// that two spellings (letter case on a Mac volume) count as one. None
    /// for one file with several links: a second spelling and a second link
    /// look the same.
    fn one_entry(at: (u64, u64, u64), gone: (u64, u64, u64)) -> Option<bool> {
        if (at.0, at.1) != (gone.0, gone.1) {
            return Some(false);
        }
        (gone.2 == 1).then_some(true)
    }

    /// True when `--consume` of the entry `gone` leaves no file at `path`:
    /// `path` is that entry, or a link that leads through it. None when the
    /// identity of the files cannot tell.
    fn removed_by(path: &str, gone: &str) -> Option<bool> {
        let gone = Path::new(gone);
        let (name, kept) = (entry(gone)?, identity(gone)?);
        let mut at = PathBuf::from(path);
        for _ in 0..40 {
            if entry(&at).is_some_and(|found| found == name) || one_entry(identity(&at)?, kept)? {
                return Some(true);
            }
            let (Ok(next), Some(up)) = (std::fs::read_link(&at), at.parent()) else {
                return Some(false);
            };
            at = up.join(next);
        }
        Some(false)
    }

    /// True when a source path starts with `~name`: Python reads that home
    /// folder from the password database, or stops with a traceback.
    fn names_another_home(args: &Parsed) -> bool {
        ["repo", "doc", "web", "context", "file"]
            .into_iter()
            .any(|kind| {
                args.list(kind).iter().any(|spec| {
                    let spec: &str = spec;
                    let path = match kind {
                        "repo" => Some(spec),
                        "web" => spec.rsplit_once(':').map(|(_, path)| path),
                        _ => spec.split_once(':').map(|(_, path)| path),
                    };
                    path.map(super::super::rust28b2_indie::py_path)
                        .and_then(|path| path.strip_prefix('~').map(str::to_owned))
                        .is_some_and(|rest| !(rest.is_empty() || rest.starts_with('/')))
                })
            })
    }

    fn start(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
        let project = args.text("project")?;
        if names_another_home(args) {
            return fail(
                ctx,
                "learn.start",
                "valueerror",
                "careerbrew does not look up a home folder by account name; give the full path, or a path that starts with ~/",
            );
        }
        if !plain_text(project) {
            return None;
        }
        let consume = args.flag("consume");
        let root = ctx.root.as_path();
        let slug = lp::slug(project);
        if !dirs_ok(root, &["learn", &slug]) {
            return None;
        }
        let folder = root.join("learn").join(&slug);
        // Serialize both import paths with concept imports from the first
        // manifest read until the saved copies have been verified.
        let _project =
            careerbrew_vault::lock::acquire_parent(&folder.join("manifest.json")).ok()?;
        if !args.list("repo").is_empty() {
            return start_with_repo(args, ctx, terms);
        }
        let manifest = read_map(&folder.join("manifest.json"))?;
        let mut specs: Vec<Spec> = Vec::new();
        // Python stages the sources one by one, so a missing file stops it
        // after the earlier sources are written and consumed.
        let mut missing: Option<String> = None;
        'sources: for kind in ["doc", "web", "context", "file"] {
            for spec in args.list(kind) {
                let split = if kind == "web" {
                    spec.rsplit_once(':')
                } else {
                    spec.split_once(':')
                };
                // A bad spec is a `ValueError` with its repr: Python.
                let (label, path) = split?;
                if label.is_empty() || path.is_empty() || !plain_text(label) || !plain_text(path) {
                    return None;
                }
                let path = source_path(path)?;
                let is_file = match std::fs::metadata(&path) {
                    Ok(meta) => meta.is_file(),
                    Err(error) => match error.kind() {
                        ErrorKind::NotFound | ErrorKind::NotADirectory => false,
                        _ => return None,
                    },
                };
                let mut consumed = false;
                if consume && is_file {
                    for earlier in &specs {
                        consumed |= removed_by(&path, &earlier.src)?;
                    }
                }
                if !is_file || consumed {
                    missing = Some(format!("no file {path} for --{kind} {label}"));
                    break 'sources;
                }
                let text = String::from_utf8(std::fs::read(&path).ok()?).ok()?;
                let name = Path::new(&path).file_name()?.to_str()?;
                let tail = lp::slug(label);
                let ext = match suffix(name) {
                    "" => ".md",
                    other => other,
                };
                let key = format!("{kind}:{tail}");
                specs.push(Spec {
                    kind,
                    label: label.to_owned(),
                    file: format!("inputs/{kind}/{tail}{ext}"),
                    key,
                    src: path,
                    hash: careerbrew_day::sha256_hex(&text),
                    text,
                });
            }
        }
        if consume {
            if let Err(error) = lp::check_import_keys(specs.iter().map(|spec| spec.key.as_str())) {
                return learn_fail(ctx, "learn.start", error);
            }
        }
        if specs.is_empty() && missing.is_none() && manifest.is_empty() {
            touch_dirs(root, std::slice::from_ref(&folder))?;
            return fail(
                ctx,
                "learn.start",
                "valueerror",
                "name at least one source: --repo PATH, --doc LABEL:FILE, --web URL:FILE, --context LABEL:FILE, or --file LABEL:FILE",
            );
        }
        // `old`: the stored sources by key (unique string keys).
        let mut new: Vec<(String, Canon)> = Vec::new();
        for source in manifest_sources(&manifest)? {
            let key = str_of(source, "key")?;
            if new.iter().any(|(k, _)| k == key) {
                return None;
            }
            new.push((key.to_owned(), Canon::Map(source.to_vec())));
        }
        // A key given twice is compared with the stored source both times.
        let old = new.clone();
        let mut stale: Vec<String> = Vec::new();
        match get(&manifest, "stale") {
            None => {}
            Some(Canon::List(items)) => {
                for item in items {
                    let Canon::Str(text) = item else {
                        return None;
                    };
                    stale.push(text.clone());
                }
            }
            Some(_) => return None,
        }
        let [stamp, _, _] = stamps(root)?;
        let mut changed: Vec<String> = Vec::new();
        let mut unchanged: Vec<String> = Vec::new();
        let mut writes: Vec<(&Spec, bool)> = Vec::new();
        for spec in &specs {
            let at = new.iter().position(|(k, _)| *k == spec.key);
            let stored = old.iter().find(|(k, _)| *k == spec.key);
            let same = stored.is_some_and(|(_, source)| {
                pairs(source)
                    .and_then(|p| get(p, "hash"))
                    .is_some_and(|h| matches!(h, Canon::Str(t) if *t == spec.hash))
            });
            if same {
                unchanged.push(spec.key.clone());
            } else {
                changed.push(spec.key.clone());
            }
            writes.push((spec, same));
            let entry = if same {
                let mut kept = pairs(&stored?.1)?.to_vec();
                if consume && str_of(&kept, "file")? != spec.file {
                    return fail(
                        ctx,
                        "learn.start",
                        "valueerror",
                        "saved filename differs, kept the source",
                    );
                }
                match kept
                    .iter_mut()
                    .find(|(k, _)| matches!(k, Canon::Str(n) if n == "staged_at"))
                {
                    Some((_, v)) => *v = s(&stamp),
                    None => kept.push((s("staged_at"), s(&stamp))),
                }
                Canon::Map(kept)
            } else {
                Canon::Map(vec![
                    (s("key"), s(&spec.key)),
                    (s("kind"), s(spec.kind)),
                    (s("label"), s(&spec.label)),
                    (s("file"), s(&spec.file)),
                    (s("hash"), s(&spec.hash)),
                    (s("staged_at"), s(&stamp)),
                ])
            };
            match at {
                Some(i) => new[i].1 = entry,
                None => new.push((spec.key.clone(), entry)),
            }
        }
        for key in &changed {
            if old.iter().any(|(k, _)| k == key) && !stale.contains(key) {
                stale.push(key.clone());
            }
        }
        stale.sort();
        stale.dedup();
        let mut sources = new.clone();
        sources.sort_by(|a, b| a.0.cmp(&b.0));
        let strings = |items: &[String]| Canon::List(items.iter().map(|t| s(t)).collect());
        let record = Canon::Map(vec![
            (s("project"), s(project)),
            (
                s("sources"),
                Canon::List(sources.into_iter().map(|(_, v)| v).collect()),
            ),
            (
                s("freshness"),
                Canon::Map(vec![
                    (s("changed"), strings(&changed)),
                    (s("unchanged"), strings(&unchanged)),
                ]),
            ),
            (s("stale"), strings(&stale)),
        ]);
        if !tidy(&record) {
            return None;
        }
        if let Some(message) = &missing {
            if writes.is_empty() {
                touch_dirs(root, std::slice::from_ref(&folder))?;
                return fail(ctx, "learn.start", "filenotfounderror", message);
            }
        }
        let context = context()?;
        let store = context.store();
        // Even a source whose hash is unchanged must be readable before
        // --consume can remove the user's input file.
        for (spec, _) in &writes {
            if !dirs_ok(&folder, &["inputs", spec.kind]) {
                return None;
            }
            store.read_bytes(&folder.join(&spec.file), false).ok()?;
        }
        store.prepare_write_key().ok()?;
        touch_dirs(root, std::slice::from_ref(&folder))?;
        for (spec, same) in &writes {
            if !same
                && store
                    .write_text(&folder.join(&spec.file), &spec.text)
                    .is_err()
            {
                return fail(ctx, "learn.start", "oserror", "could not save the source");
            }
        }
        if missing.is_none()
            && store
                .write_json(&folder.join("manifest.json"), &record)
                .is_err()
        {
            return fail(ctx, "learn.start", "oserror", "could not save the manifest");
        }
        if consume {
            for (spec, _) in writes {
                if let Err(error) = lp::consume_verified(
                    &store,
                    Path::new(&spec.src),
                    &folder.join(&spec.file),
                    spec.text.as_bytes(),
                ) {
                    return learn_fail(ctx, "learn.start", error);
                }
            }
        }
        if let Some(message) = &missing {
            return fail(ctx, "learn.start", "filenotfounderror", message);
        }
        emit(
            ctx,
            "learn.start",
            &[
                ("changed", F::I(changed.len() as i64)),
                ("sources", F::I(new.len() as i64)),
                ("status", F::S("ok")),
            ],
        );
        let staged = format!(
            "{project}: {} source(s) staged; changed: {}; unchanged: {}",
            new.len(),
            if changed.is_empty() {
                "none".to_owned()
            } else {
                changed.join(", ")
            },
            unchanged.len()
        );
        let next = format!("next: write notes (careerbrew learn note {project} <section>/<note>.md --set FILE), then careerbrew learn concepts {project} FILE");
        done(say_text(&staged, terms) + &say_text(&next, terms))
    }

    // ---------- learn tour add ----------

    /// `re.fullmatch(r"[a-z0-9][a-z0-9-]*", name)`.
    fn tour_name(name: &str) -> bool {
        let b = name.as_bytes();
        !b.is_empty()
            && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
            && b.iter()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
    }

    /// `len(text.splitlines())` after universal newlines (`read_text`).
    fn line_count(text: &str) -> usize {
        let mut count = 0;
        let mut open = false;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let brk = matches!(
                c,
                '\n' | '\r'
                    | '\u{0b}'
                    | '\u{0c}'
                    | '\u{1c}'
                    | '\u{1d}'
                    | '\u{1e}'
                    | '\u{85}'
                    | '\u{2028}'
                    | '\u{2029}'
            );
            if brk {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                count += 1;
                open = false;
            } else {
                open = true;
            }
        }
        count + usize::from(open)
    }

    /// True when no JSON object in `text` names a key twice; None (refuse)
    /// for a key with an escape, or text this scan cannot follow.
    fn unique_keys(text: &str) -> Option<bool> {
        // One frame per open bracket: Some(keys) for an object.
        let mut frames: Vec<Option<Vec<String>>> = Vec::new();
        let mut expect_key = false;
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '{' => {
                    frames.push(Some(Vec::new()));
                    expect_key = true;
                }
                '[' => {
                    frames.push(None);
                    expect_key = false;
                }
                '}' | ']' => {
                    frames.pop()?;
                    expect_key = false;
                }
                ',' => expect_key = matches!(frames.last(), Some(Some(_))),
                '"' => {
                    let mut body = String::new();
                    loop {
                        match chars.next()? {
                            '"' => break,
                            '\\' => {
                                if expect_key {
                                    return None;
                                }
                                body.push('\\');
                                body.push(chars.next()?);
                            }
                            other => body.push(other),
                        }
                    }
                    if expect_key {
                        let Some(Some(keys)) = frames.last_mut() else {
                            return None;
                        };
                        if keys.contains(&body) {
                            return Some(false);
                        }
                        keys.push(body);
                        expect_key = false;
                    }
                }
                _ => {}
            }
        }
        frames.is_empty().then_some(true)
    }

    /// `str(tour.get(key, ""))` for an absent, null or string value; None
    /// (refuse) for any other type.
    fn text_of<'a>(p: &'a [(Canon, Canon)], key: &str) -> Option<&'a str> {
        match get(p, key) {
            None => Some(""),
            Some(Canon::Null) => Some("None"),
            Some(Canon::Str(text)) => Some(text),
            Some(_) => None,
        }
    }

    /// `tour.check`: the problems, or None when Python could read the
    /// tour or its project differently.
    fn tour_problems(folder: &Path, tour: &[(Canon, Canon)]) -> Option<Vec<String>> {
        let manifest = read_map(&folder.join("manifest.json"))?;
        let mut repos: Vec<(&str, &str)> = Vec::new();
        for source in manifest_sources(&manifest)? {
            if str_of(source, "kind") != Some("repo") {
                continue;
            }
            let label = str_of(source, "label")?;
            let path = str_of(source, "path")?;
            if repos.iter().any(|(l, _)| *l == label) || !path.starts_with('/') || !plain_path(path)
            {
                return None;
            }
            repos.push((label, path));
        }
        let known: Vec<String> = concept_rows(folder)?
            .iter()
            .map(|c| str_of(c, "id").map(str::to_owned))
            .collect::<Option<_>>()?;
        let repo = text_of(tour, "repo")?;
        let Some((_, path)) = repos.iter().find(|(l, _)| *l == repo) else {
            let mut labels: Vec<&str> = repos.iter().map(|(l, _)| *l).collect();
            labels.sort();
            let named = if labels.is_empty() {
                "none staged".to_owned()
            } else {
                labels.join(", ")
            };
            return Some(vec![format!("repo must be a staged repo: {named}")]);
        };
        let repo_dir = Path::new(path);
        let repo_name = repo_dir.file_name()?.to_str()?;
        let mut problems = Vec::new();
        if text_of(tour, "title")?.trim().is_empty() {
            problems.push("a tour needs a title".to_owned());
        }
        let steps: &[Canon] = match get(tour, "steps") {
            None => &[],
            Some(Canon::List(items)) => items,
            Some(_) => return None,
        };
        if steps.is_empty() {
            problems.push("a tour needs at least one step".to_owned());
        }
        for (i, step) in steps.iter().enumerate() {
            let i = i + 1;
            let step = pairs(step)?;
            let file = match get(step, "file") {
                None | Some(Canon::Null) => None,
                Some(Canon::Str(text)) => Some(text.as_str()),
                Some(_) => return None,
            };
            let target = match file {
                Some(text) if !text.is_empty() => {
                    if !plain_path(text) {
                        return None;
                    }
                    let joined = repo_dir.join(text);
                    match std::fs::metadata(&joined) {
                        Ok(meta) => meta.is_file().then_some(joined),
                        // `Path.is_file` reads these as "no"; it raises on
                        // other errors.
                        Err(error)
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                            ) =>
                        {
                            None
                        }
                        Err(_) => return None,
                    }
                }
                _ => None,
            };
            let Some(target) = target else {
                problems.push(format!(
                    "step {i}: no file {} in {repo_name}",
                    file.unwrap_or("None")
                ));
                continue;
            };
            let bytes = std::fs::read(&target).ok()?;
            let lines = line_count(&String::from_utf8_lossy(&bytes));
            let line_ok = match get(step, "line") {
                Some(Canon::Int(n)) => {
                    let n = i64::try_from(n).ok();
                    n.is_some_and(|n| n >= 1 && n <= lines as i64)
                }
                // `isinstance(True, int)`: a bool is 1 or 0.
                Some(Canon::Bool(b)) => *b && lines >= 1,
                _ => false,
            };
            if !line_ok {
                problems.push(format!("step {i}: line must be 1 to {lines}"));
            }
            if text_of(step, "description")?.trim().is_empty() {
                problems.push(format!("step {i}: needs a description"));
            }
            match get(step, "concept") {
                None | Some(Canon::Null) => {}
                Some(Canon::Str(c)) if c.is_empty() => {}
                Some(Canon::Str(c)) => {
                    if !known.contains(c) {
                        problems.push(format!("step {i}: concept {c} is not imported"));
                    }
                }
                Some(_) => return None,
            }
        }
        Some(problems)
    }

    fn tour_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let project = args.text("project")?;
        let name = args.text("name")?;
        let file = args.text("file")?;
        let consume = args.flag("consume");
        if !plain_text(project) || file.is_empty() {
            return None;
        }
        // `Path(a.file)`: no `~` expansion.
        let file = super::super::rust28b2_indie::py_path(file);
        match std::fs::metadata(&file) {
            Ok(meta) if meta.is_file() => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let shown = careerbrew_policy::approvals::py_repr(&file);
                return ctx.python_error(
                    "learn.tour",
                    "filenotfounderror",
                    &format!("[Errno 2] No such file or directory: {shown}"),
                );
            }
            _ => return None,
        }
        let input = std::fs::read_to_string(&file).ok()?;
        // `read_text` reads universal newlines.
        let text = input.replace("\r\n", "\n").replace('\r', "\n");
        if text.starts_with('\u{feff}') {
            return ctx.python_error(
                "learn.tour",
                "jsondecodeerror",
                "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
            );
        }
        if crate::steps::no_json_at_start(&text) {
            return ctx.python_error(
                "learn.tour",
                "jsondecodeerror",
                "Expecting value: line 1 column 1 (char 0)",
            );
        }
        // The JSON reader keeps one value of a repeated key; `json.loads`
        // keeps the last one at the first one's place.
        if !unique_keys(&text)? {
            return None;
        }
        let doc = careerbrew_vault::json_yaml::json_read(&text).ok()?;
        if !tidy(&doc) {
            return None;
        }
        let tour = pairs(&doc)?;
        let root = ctx.root.as_path();
        let slug = lp::slug(project);
        if !dirs_ok(root, &["learn", &slug, "tours"]) {
            return None;
        }
        let folder = root.join("learn").join(&slug);
        let problems = tour_problems(&folder, tour)?;
        if !problems.is_empty() {
            touch_dirs(root, std::slice::from_ref(&folder))?;
            return fail(
                ctx,
                "learn.tour",
                "valueerror",
                &format!("tour not added:\n  {}", problems.join("\n  ")),
            );
        }
        if !tour_name(name) {
            touch_dirs(root, std::slice::from_ref(&folder))?;
            return fail(
                ctx,
                "learn.tour",
                "valueerror",
                "a tour name is lowercase letters, digits, and hyphens",
            );
        }
        let mut record = tour.to_vec();
        match record
            .iter_mut()
            .find(|(k, _)| matches!(k, Canon::Str(n) if n == "approved"))
        {
            Some((_, v)) => *v = Canon::Null,
            None => record.push((s("approved"), Canon::Null)),
        }
        let steps = match get(tour, "steps") {
            Some(Canon::List(items)) => items.len(),
            _ => return None,
        };
        let context = context()?;
        let store = context.store();
        let path = folder.join("tours").join(format!("{name}.json"));
        store.read_bytes(&path, false).ok()?;
        store.prepare_write_key().ok()?;
        touch_dirs(root, std::slice::from_ref(&folder))?;
        // By file, not by name: a link or a case-blind disk gives the saved
        // tour another name. Asked before the write replaces it (#3296).
        let saved_input = matches!(
            (std::fs::metadata(&file), std::fs::metadata(&path)),
            (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino())
        );
        if store.write_json(&path, &Canon::Map(record)).is_err() {
            return fail(ctx, "learn.tour", "oserror", "could not save the tour");
        }
        emit(
            ctx,
            "learn.tour",
            &[("action", F::S("add")), ("steps", F::I(steps as i64))],
        );
        if consume && !saved_input {
            use super::super::rust12::{consume_error, consume_input, CHANGED_INPUT};
            if let Err(error) = consume_input(&file, &input, &[&path]) {
                let message = match error {
                    CHANGED_INPUT => "The input changed during the import. Kept the source. The earlier version is saved. Check it and retry the import.",
                    other => other,
                };
                return Some(consume_error(ctx, "learn.tour", message));
            }
        }
        let kept = if consume && saved_input {
            "The input is the saved tour. Kept it.\n"
        } else {
            ""
        };
        done(format!(
            "tour {name}: {steps} step(s), not yet approved; a maintainer runs: careerbrew learn tour approve {project} {name} --by NAME\n{kept}"
        ))
    }

    struct Graded<'a> {
        project: &'a str,
        concept: &'a str,
        result: &'a str,
        confidence: &'a str,
        level: &'a str,
        mode: &'a str,
        kind: &'a str,
        seconds: Option<i64>,
    }

    /// Runs `work` under the clock Python reads, then puts the pin back.
    fn pinned<T>(root: &Path, work: impl FnOnce() -> T) -> Option<T> {
        let pin = careerbrew_vault::clock::read().ok();
        let ok = pin_clock(root).is_some();
        let out = ok.then(work);
        match &pin {
            Some(value) => std::env::set_var("CAREERBREW_NOW", value),
            None => std::env::remove_var("CAREERBREW_NOW"),
        }
        out
    }

    /// An error of the learn crate, as `cli.main` reports the same one.
    fn learn_fail(
        ctx: &Ctx,
        command: &str,
        error: careerbrew_projects::ProjectError,
    ) -> Option<Outcome> {
        let class = error.class.to_ascii_lowercase();
        // `str(KeyError)` is the message's repr.
        let message = match error.class {
            "KeyError" if error.message.contains('\'') => format!("\"{}\"", error.message),
            "KeyError" => format!("'{}'", error.message),
            _ => error.message,
        };
        fail(ctx, command, &class, &message)
    }

    /// `learn answer` in a graded mode: `project.answer` moves the card, the
    /// retests and the log.
    fn graded_answer(ctx: &Ctx, given: &Graded) -> Option<Outcome> {
        let root = ctx.root.as_path();
        context()?.store().prepare_write_key().ok()?;
        let slug = lp::slug(given.project);
        // The faithful scheduler, on this project's deck.
        let review = |concept: &str, rating: &str, at, seconds, model: &mut serde_json::Value| {
            use careerbrew_learn::error;
            use careerbrew_tutor::{cards, fsrs::CardState};
            let folder = careerbrew_learn::project::folder(root, given.project);
            let cards = careerbrew_learn::cards::all_cards(root, &folder)?;
            let card = cards
                .get(concept)
                .ok_or_else(|| error("KeyError", format!("unknown card {concept}")))?;
            let topic = card
                .get("topic")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let [state, reviews, meta] =
                ["card-state.json", "card-reviews.jsonl", "card-meta.json"]
                    .map(|name| format!("learn/{slug}/srs/{name}"));
            let files = careerbrew_tutor::cards::ReviewFiles {
                state: &state,
                reviews: &reviews,
                meta: &meta,
            };
            let _deck = careerbrew_vault::lock::acquire_parent(&root.join(&state))
                .map_err(|_| error("OSError", "check card-state.json"))?;
            let history = careerbrew_learn::read_jsonl(root, &reviews)
                .map_err(|_| error("OSError", "check card-reviews.jsonl"))?;
            let pending = &mut model[lp::PENDING_ANSWER];
            let invalid = || error("ValueError", "check the pending answer in model.json");
            let (next, row) = if pending.get("review").is_some() {
                let row = pending["review"].clone();
                if row["card"] != concept || !row["leech"].is_boolean() {
                    return Err(invalid());
                }
                let position = pending["reviews"].as_u64().ok_or_else(invalid)? as usize;
                if history.len() != position {
                    if history.get(position) == Some(&row) {
                        return Ok(row);
                    }
                    return Err(error(
                        "ValueError",
                        "check card-reviews.jsonl before retrying",
                    ));
                }
                let schedule: serde_json::Value =
                    serde_json::from_str(pending["schedule"].as_str().ok_or_else(invalid)?)
                        .map_err(|_| invalid())?;
                let next = CardState::from_json(&schedule["next"]).map_err(|_| invalid())?;
                let states = careerbrew_learn::read_json(root, &state, serde_json::json!({}))?;
                if states[concept] != schedule["previous"] && states[concept] != schedule["next"] {
                    return Err(error("ValueError", "check card-state.json before retrying"));
                }
                (next, row)
            } else {
                let (next, row, previous) =
                    cards::prepare::<false>(root, &files, topic, concept, rating, at, seconds)
                        .map_err(|e| error(e.class, e.message))?;
                // The project model reader accepts integers but no floats.
                pending["schedule"] =
                    serde_json::json!({"previous":previous,"next":next.to_json()})
                        .to_string()
                        .into();
                pending["review"] = row.clone();
                pending["reviews"] = history.len().into();
                (next, row)
            };
            if row["leech"] == true && root.join(&meta).is_symlink() {
                return Err(error("ValueError", "check the link at card-meta.json"));
            }
            // Save the exact fuzz draw and both log positions before moving the card.
            careerbrew_learn::write_json(root, &format!("learn/{slug}/model.json"), model)
                .map_err(|_| error("OSError", "check model.json"))?;
            cards::publish(root, &files, &next, &row, None)
                .map_err(|_| error("OSError", "check card-state.json, card-meta.json and card-reviews.jsonl and retry the answer"))?;
            Ok(row)
        };
        let row = pinned(root, || {
            careerbrew_learn::project::answer_with(
                root,
                given.project,
                given.concept,
                given.result,
                given.confidence,
                given.level,
                given.mode,
                given.kind,
                given.seconds,
                None,
                &review,
            )
        })?;
        let row = match row {
            Ok(row) => row,
            Err(error) => return learn_fail(ctx, "learn.answer", error),
        };
        emit(ctx, "learn.answer", &[("status", F::S(given.result))]);
        let mut out = format!("{}: {}", given.concept, given.result);
        if row["mastered"] == true {
            out.push_str("; mastered (retests at +1 and +7 days)");
        }
        if given.confidence == "high" && given.result == "wrong" {
            out.push_str(" misconception: high confidence and wrong; drill it first");
        }
        if row["leech"] == true {
            out.push_str("; leech: forgotten many times, rewrite its note and questions");
        }
        out.push('\n');
        done(out)
    }

    /// `learn start` with a checkout: `project.start` reads its docs and
    /// commit.
    fn start_with_repo(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
        let project = args.text("project")?;
        let root = ctx.root.as_path();
        if !plain_text(project) || !dirs_ok(root, &["learn", &lp::slug(project)]) {
            return None;
        }
        let specs = ["repo", "doc", "web", "context", "file"]
            .into_iter()
            .flat_map(|kind| {
                args.list(kind)
                    .iter()
                    .map(move |spec| (kind.to_owned(), spec.to_string()))
            })
            .collect::<Vec<_>>();
        context()?.store().prepare_write_key().ok()?;
        let consume = args.flag("consume");
        let manifest = pinned(root, || {
            lp::start_with_notes(root, project, &specs, consume)
        })?;
        let (manifest, notes) = match manifest {
            Ok(manifest) => manifest,
            Err(error) => return learn_fail(ctx, "learn.start", error),
        };
        let listed = |key: &str| careerbrew_learn::strings(manifest["freshness"].get(key));
        let (changed, unchanged) = (listed("changed"), listed("unchanged"));
        let count = manifest["sources"].as_array().map_or(0, Vec::len);
        emit(
            ctx,
            "learn.start",
            &[
                ("changed", F::I(changed.len() as i64)),
                ("sources", F::I(count as i64)),
                ("status", F::S("ok")),
            ],
        );
        let staged = format!(
            "{project}: {count} source(s) staged; changed: {}; unchanged: {}",
            if changed.is_empty() {
                "none".to_owned()
            } else {
                changed.join(", ")
            },
            unchanged.len()
        );
        let next = format!("next: write notes (careerbrew learn note {project} <section>/<note>.md --set FILE), then careerbrew learn concepts {project} FILE");
        let mut output = say_text(&staged, terms);
        for note in notes {
            output.push_str(&say_text(&note, terms));
        }
        done(output + &say_text(&next, terms))
    }

    /// `json.dumps(rows, indent=2)` of the replay candidates, in their key
    /// order.
    fn candidates_json(rows: &[serde_json::Value]) -> String {
        let quote = |value: &serde_json::Value| {
            let mut out = String::new();
            crate::render::py_string(value.as_str().unwrap_or_default(), &mut out);
            out
        };
        let list = |value: &serde_json::Value| match value.as_array() {
            Some(items) if !items.is_empty() => format!(
                "[\n      {}\n    ]",
                items
                    .iter()
                    .map(quote)
                    .collect::<Vec<_>>()
                    .join(",\n      ")
            ),
            _ => "[]".to_owned(),
        };
        if rows.is_empty() {
            return "[]".to_owned();
        }
        let rows = rows
            .iter()
            .map(|row| {
                format!(
                    "  {{\n    \"pr\": {},\n    \"sha\": {},\n    \"title\": {},\n    \"tests\": {},\n    \"sources\": {},\n    \"files\": {}\n  }}",
                    row["pr"],
                    quote(&row["sha"]),
                    quote(&row["title"]),
                    list(&row["tests"]),
                    list(&row["sources"]),
                    row["files"]
                )
            })
            .collect::<Vec<_>>();
        format!("[\n{}\n]", rows.join(",\n"))
    }

    /// `learn replay list`, `start` and `check`: git and the PR's own tests.
    fn replay_step(name: &str, args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
        use careerbrew_learn::replay;

        let project = args.text("project")?;
        let root = ctx.root.as_path();
        let slug = lp::slug(project);
        if !plain_text(project) || !dirs_ok(root, &["learn", &slug, "replay"]) {
            return None;
        }
        let supplied = match args.get("repo") {
            Arg::Missing => None,
            _ => Some(args.text("repo")?).filter(|repo| !repo.is_empty()),
        };
        let folder = root.join("learn").join(&slug);
        context()?.store().prepare_write_key().ok()?;
        touch_dirs(root, std::slice::from_ref(&folder))?;
        let say = |lines: Vec<String>| {
            lines
                .iter()
                .map(|line| say_text(line, terms))
                .collect::<String>()
        };
        let ran = |stdout: String, code: i32| {
            Some(Outcome {
                stdout,
                stderr: String::new(),
                code,
                emit_event: true,
            })
        };
        if name == "learn.replay.list" {
            let limit = usize::try_from(args.int("limit")?).ok()?;
            let rows = replay::repo(root, project, supplied)
                .and_then(|repo| replay::candidates(&repo, limit));
            let rows = match rows {
                Ok(rows) => rows,
                Err(error) => return learn_fail(ctx, "learn.replay", error),
            };
            if args.flag("json") {
                return ran(say(vec![candidates_json(&rows)]), 0);
            }
            let mut lines = rows
                .iter()
                .map(|row| {
                    format!(
                        "  #{:<5} {} test file(s)  {}",
                        row["pr"].as_u64().unwrap_or(0),
                        row["tests"].as_array().map_or(0, Vec::len),
                        row["title"].as_str().unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>();
            lines.push(format!(
                "{} small PR(s); start one: careerbrew learn replay start {project} <pr>",
                rows.len()
            ));
            return ran(say(lines), 0);
        }
        let pr = u64::try_from(args.int("pr")?).ok()?;
        if name == "learn.replay.start" {
            let python = match args.get("python") {
                Arg::Missing => None,
                _ => Some(args.text("python")?).filter(|python| !python.is_empty()),
            };
            let task = pinned(root, || replay::start(root, project, pr, supplied, python))?;
            let task = match task {
                Ok(task) => task,
                Err(error) => return learn_fail(ctx, "learn.replay", error),
            };
            // The PR's file count, for the event row.
            let files = replay::repo(root, project, supplied)
                .and_then(|repo| replay::candidates(&repo, 10_000))
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row["pr"].as_u64() == Some(pr))
                        .and_then(|row| row["files"].as_i64())
                })
                .unwrap_or_default();
            emit(
                ctx,
                "learn.replay",
                &[("action", F::S("start")), ("files", F::I(files))],
            );
            let tests = careerbrew_learn::strings(task.get("tests")).join(", ");
            if task["resumed"] == true {
                return ran(
                    say(vec![format!(
                        "Kept your work. {}",
                        replay::restart(root, project, pr)
                    )]),
                    0,
                );
            }
            return ran(
                say(vec![
                    format!("PR #{pr}: {}", task["title"].as_str().unwrap_or_default()),
                    format!(
                        "code at {} is from just before the PR; these tests now fail: {tests}",
                        task["dir"].as_str().unwrap_or_default()
                    ),
                    format!("make them pass, then: careerbrew learn replay check {project} {pr}"),
                ]),
                0,
            );
        }
        let history = folder.join("replay.jsonl");
        if context()?.store().read_jsonl(&history, false).is_err() {
            return fail(
                ctx,
                "learn.replay",
                "oserror",
                "check replay.jsonl before running the replay",
            );
        }
        // The PR's tests get the clock this command was started with.
        let now = careerbrew_vault::clock::raw();
        let check = || replay::check_at(root, project, pr, now.as_deref());
        let result = match pinned(root, check)? {
            Ok(result) => result,
            Err(error) => return learn_fail(ctx, "learn.replay", error),
        };
        let passed = result["passed"] == true;
        let status = if passed { "pass" } else { "fail" };
        emit(
            ctx,
            "learn.replay",
            &[("action", F::S("check")), ("status", F::S(status))],
        );
        ran(
            say(vec![format!(
                "PR #{pr}: {status} ({})",
                result["last"].as_str().unwrap_or_default()
            )]),
            i32::from(!passed),
        )
    }

    #[cfg(test)]
    mod identity_tests {
        use super::{identity, one_entry, removed_by};

        #[test]
        fn a_source_is_known_by_its_file_identity() {
            let dir = tempfile::tempdir().unwrap();
            let at = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
            std::fs::write(at("n.md"), "a").unwrap();
            std::fs::write(at("other.md"), "a").unwrap();
            std::os::unix::fs::symlink("n.md", at("link.md")).unwrap();
            let one = identity(at("n.md").as_ref()).unwrap();
            // A second spelling of a file with one link, as on a Mac volume.
            assert_eq!(one_entry(one, one), Some(true));
            assert_eq!(removed_by(&at("n.md"), &at("n.md")), Some(true));
            assert_eq!(removed_by(&at("link.md"), &at("n.md")), Some(true));
            assert_eq!(removed_by(&at("other.md"), &at("n.md")), Some(false));
            // Only where the volume ignores letter case.
            if std::path::Path::new(&at("N.md")).exists() {
                assert_eq!(removed_by(&at("N.md"), &at("n.md")), Some(true));
            }
            std::fs::hard_link(at("n.md"), at("hard.md")).unwrap();
            assert_eq!(removed_by(&at("hard.md"), &at("n.md")), None);
        }
    }
}
/// `2026W47`, `2026-W47` or either with a day: the ISO week forms.
fn week_form(text: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let (Some(year), Some(rest)) = (text.get(..4), text.get(4..)) else {
        return false;
    };
    let (week, dashed) = match (rest.strip_prefix("-W"), rest.strip_prefix('W')) {
        (Some(week), _) => (week, true),
        (None, Some(week)) => (week, false),
        (None, None) => return false,
    };
    // No day, or one day digit in the same form as the week: `-5` or `5`.
    let day = week.get(2..).map(|day| match day {
        "" => true,
        _ if dashed => day.len() == 2 && day.strip_prefix('-').is_some_and(digits),
        _ => day.len() == 1 && digits(day),
    });
    digits(year) && week.get(..2).is_some_and(digits) && day == Some(true)
}
