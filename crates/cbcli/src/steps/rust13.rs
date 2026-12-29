//! Native CLI handlers owned by `rust-13` (see `steps/mod.rs`): the parts of
//! `work feed` and `work team` whose Python result is fixed text or reads one
//! small record.
//!
//! Python's `cmd_work_feed` and `cmd_work_team` (`src/careerbrew/cli.py`)
//! are the reference. Each handler serves only these cases and refuses
//! (exit 64, Python runs it) before any write otherwise:
//! - `work feed rules` with no `work/feed-rules.yaml` (the built-in rules),
//! - `work feed show` and `work feed links` with no feed events file,
//! - `work feed open` when names are hidden (stdout is not a terminal and no
//!   plugin policy grants business reading),
//! - `work team list` (text and `--json`), with names where business data
//!   shows and hidden elsewhere, when the roster has the plain shape
//!   `team.load` reads. A terminal with a plugin refuses (#1420).
//!
//! Wave 4 adds, each only in the case described at its handler:
//! - `work team add` and `work team remove` (a plain roster, no feed data
//!   for a write, their errors in any folder),
//! - `work team feed` with matching events and `work feed retriage` with retained originals,
//! - `work feed mark` with stored events, and both mark and research with no events (their
//!   `FeedError` lines).
//!
//! File ingest and early errors:
//! - `work feed add FILE` with JSONL events or an early input error,
//! - `work feed transcript` for configured tool replies and its input errors,
//! - `work feed cycle` with no required source or a stored direct batch.
//!
//! Wave 8 adds `day inbox` (and `--group G`) when names are hidden.
//! Plaintext and encrypted homes use the same goal and task proposals,
//! retain decided and expired items and emit the `day.inbox` event.
//!
//! #1255 adds `day accept`, `dismiss`, `reopen`, `answer`, `accept-all` and
//! `dismiss-all` over `careerbrew_day::inbox`. It refuses the accept of a
//! `feed-task` or `feed-rule` suggestion, and the inputs that module names.
//!
//! Wave 9 adds `work task` for an agent's proposal (its inbox offer, the
//! `--source user` refusal and the missing `--why` error), and the
//! `LadderError` lines of `work promo`.
//!
//! Every line goes through Python's `say`, which redacts it. The handler
//! reads the terms first (`Ctx::say_terms`) and redacts each `say` text as
//! Python does; `day inbox` redacts inside, because it writes the inbox
//! after it builds its lines. Python renders a grant to read business text.
use super::rust12::{damaged, filled, load, rows, say_stop, Stop};
use super::rust28b2_collect::py_space;
use super::{say_text, Ctx, Said};
use crate::args::Parsed;
use crate::handover::blame;
use crate::{events, Outcome};
use careerbrew_feed::transcript::python_lines;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust13.rs`.
pub const COMMANDS: &[&str] = &[
    "work.feed.analyze",
    "work.feed.pending",
    "work.feed.rules",
    "work.feed.show",
    "work.feed.links",
    "work.feed.open",
    "work.team.list",
    "work.team.add",
    "work.team.remove",
    "work.team.feed",
    "work.feed.retriage",
    "work.feed.mark",
    "work.feed.research",
    "work.feed.add",
    "work.feed.transcript",
    "work.feed.cycle",
    "day.inbox",
    "work.task",
    "work.promo",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-13",
    commands: COMMANDS,
    run,
};

const HIDDEN: &str =
    "stdout is not a terminal and no plugin policy allows agents to read business data";

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if matches!(name, "work.promo" | "work.feed.add") {
        if let Some(stop) = ctx.incomplete_plugin_stop() {
            return Some(stop);
        }
    }
    if name == "day.inbox" && ctx.incomplete_feed_plugins() {
        return None;
    }
    if name == "work.team.add"
        && ctx.terminal()
        && ctx.plugins_present()
        && careerbrew_setup::redaction::installed()?.is_empty()
    {
        return None;
    }
    let show_name =
        name == "work.team.add" && ctx.check_terminal_write(ctx.business_visibility()?)?;
    let reads_visibility = matches!(
        name,
        "work.team.list"
            | "work.team.add"
            | "work.team.feed"
            | "work.feed.show"
            | "work.feed.links"
            | "work.feed.open"
            | "work.feed.pending"
            | "work.feed.rules"
            | "work.team.remove"
            | "work.feed.cycle"
            | "work.feed.mark"
            | "work.feed.retriage"
            | "work.promo"
            | "day.inbox"
    );
    if !ctx.root.is_absolute() {
        return None;
    }
    // Python never reads the grant for the other commands, so a readable
    // one is served; a policy Rust cannot read hands over.
    if !reads_visibility {
        ctx.business_visibility()?;
    }
    // Read before any write: this refusal must come first.
    let terms = ctx.say_terms()?;
    // One `say` text: one line, an `error:` line, or a JSON text.
    let one = |outcome: Outcome| super::said(outcome, &terms, Said::One);
    // One `say` per line: each line holds fixed words, counts and printable
    // values only.
    let lines = |outcome: Outcome| super::said(outcome, &terms, Said::Lines);
    match name {
        "work.feed.analyze" => one(feed_analyze(args, ctx)?),
        "work.feed.pending" => one(feed_pending(ctx)?),
        "work.feed.rules" => rules(ctx, &terms),
        "work.feed.show" => feed_show(args, ctx, &terms),
        "work.feed.links" => feed_links(args, ctx, &terms),
        "work.feed.open" => open(args, ctx, &terms),
        // The JSON text is one `say` text over several lines.
        "work.team.list" if args.flag("json") => one(team_list(args, ctx, &terms)?),
        // It hides the terms in each row itself: a saved name can break a line.
        "work.team.list" => team_list(args, ctx, &terms),
        "work.team.add" => one(team_add(args, ctx, show_name)?),
        "work.team.remove" => one(team_remove(args, ctx)?),
        "work.team.feed" => team_feed(args, ctx, &terms),
        "work.feed.retriage" => one(feed_retriage(ctx)?),
        "work.feed.mark" => one(feed_mark(args, ctx)?),
        "work.feed.research" => one(feed_research(args, ctx)?),
        "work.feed.add" => one(feed_add(args, ctx)?),
        "work.feed.transcript" => {
            let outcome = feed_transcript(args, ctx)?;
            if outcome.code == 2 {
                one(outcome)
            } else {
                lines(outcome)
            }
        }
        "work.feed.cycle" => lines(feed_cycle(args, ctx, &terms)?),
        // An item id comes from the stored inbox, and the inbox is written
        // after the lines are built: this one redacts each text inside.
        "day.inbox" => day_inbox(args, ctx, &terms),
        "work.task" => lines(work_task(args, ctx, &terms)?),
        "work.promo" => {
            super::rust25::serve_promo(args, ctx, &terms).or_else(|| one(work_promo(args, ctx)?))
        }
        _ => None,
    }
}

const NO_EVENTS: &str = "no events yet: careerbrew connect slack | pagerduty | outlook, then careerbrew work feed pull (plugins: careerbrew work feed add <file.jsonl> --plugin <name>)";

fn done(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// True when nothing (not even a dangling symlink) is at `path`.
fn absent(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err()
}

/// `paths.sub(...)`: Python makes each parent folder. Refuses (None) when a
/// part exists as anything but a plain folder, where Python's `mkdir` fails
/// or follows a link.
fn make_dirs(root: &Path, parts: &[&str]) -> Option<()> {
    let mut at: PathBuf = root.to_path_buf();
    let mut chain = Vec::new();
    for part in parts {
        at = at.join(part);
        chain.push(at.clone());
    }
    for dir in &chain {
        if let Ok(meta) = std::fs::symlink_metadata(dir) {
            if !meta.is_dir() {
                return None;
            }
        }
    }
    std::fs::create_dir_all(&at).ok()?;
    Some(())
}

/// `feed.BUILTIN_RULES` as `cmd_work_feed` prints them: name, the `when`
/// clause (Python's `str` of each value), and the set fields in `SET_KEYS`
/// order.
const BUILTIN_RULES: &[(&str, &str, &str)] = &[
    ("own-action", "actor=me", "triage=mine"),
    (
        "page-handled",
        "source=pagerduty, actor=me, status=['acknowledged', 'resolved']",
        "evidence=true",
    ),
    ("bot", "actor=bot", "triage=noise"),
    (
        "page-for-me",
        "source=pagerduty, to_me=True, status=['triggered', 'acknowledged']",
        "triage=act",
    ),
    ("important-mail", "kind=mail, importance=high", "triage=act"),
    ("flagged-mail", "kind=mail, status=flagged", "triage=act"),
    (
        "asked-me",
        "kind=['dm', 'mention'], to_me=True",
        "triage=act",
    ),
    (
        "review-for-me",
        "kind=['review', 'review-request', 'review_request'], to_me=True",
        "triage=act",
    ),
    (
        "default",
        "any event",
        "triage=fyi, personal=false, evidence=false",
    ),
];

/// Redact each rule as a unit, including any line breaks inside its fields.
fn rules(ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = &ctx.root;
    let mut out = String::new();
    if !absent(&root.join("work/feed-rules.yaml")) {
        use super::rust14::{get, list};
        use super::rust28b2_collect::py_format;
        let data = super::rust14::read_yaml(root, "work/feed-rules.yaml")?;
        let own = match get(&data, "rules") {
            None => &[][..],
            value => list(value)?,
        };
        let rules = match careerbrew_feed::feed::rules(root) {
            Ok(rules) => rules,
            Err(error) => {
                let out = cli_error(
                    ctx,
                    "work.feed",
                    &error.class.to_ascii_lowercase(),
                    &error.message,
                )?;
                return super::said(out, terms, Said::One);
            }
        };
        for (rule, validated) in own.iter().zip(rules) {
            let name = validated["name"].as_str()?;
            let when = match get(rule, "when") {
                None => "any event".to_owned(),
                Some(Canon::Map(pairs)) if pairs.is_empty() => "any event".to_owned(),
                Some(Canon::Map(pairs)) => pairs
                    .iter()
                    .map(|(key, value)| {
                        let Canon::Str(key) = key else {
                            return None;
                        };
                        let value = careerbrew_setup::value::from_canon(value);
                        let rendered = match value.as_array() {
                            Some(items) => careerbrew_career::py::list_repr(
                                &items
                                    .iter()
                                    .map(|item| item.as_str().map(str::to_owned))
                                    .collect::<Option<Vec<_>>>()?,
                            ),
                            None => py_format(&value)?,
                        };
                        Some(format!("{key}={rendered}"))
                    })
                    .collect::<Option<Vec<_>>>()?
                    .join(", "),
                _ => return None,
            };
            let sets = ["triage", "personal", "evidence"]
                .into_iter()
                .filter_map(|key| get(rule, key).map(|value| (key, value)))
                .map(|(key, value)| {
                    let value = match (key, value) {
                        ("triage", Canon::Str(value)) => value.as_str(),
                        ("personal" | "evidence", Canon::Bool(true)) => "true",
                        ("personal" | "evidence", Canon::Bool(false)) => "false",
                        _ => return None,
                    };
                    Some(format!("{key}={value}"))
                })
                .collect::<Option<Vec<_>>>()?
                .join(", ");
            out.push_str(&super::say_text(
                &format!("yours     {name:<16} when {when} -> {sets}"),
                terms,
            ));
        }
    }
    make_dirs(root, &["work"])?;
    let mut builtins = String::new();
    for (name, when, sets) in BUILTIN_RULES {
        builtins.push_str(&format!("built-in  {name:<16} when {when} -> {sets}\n"));
    }
    builtins.push_str(
        "add your own (they run first): careerbrew data edit work/feed-rules.yaml, for example:\n",
    );
    builtins.push_str("  rules: [{name: alerts, when: {source: slack, channel: 'alerts-*'}, triage: noise}, {name: family, when: {text: [dentist]}, personal: true}]\n");
    builtins.push_str("then: careerbrew work feed retriage\n");
    out.push_str(&crate::say_lines(&builtins, terms));
    done(out)
}

/// The stored feed events, and whether this run prints business text.
/// Check that the selected view and the stored rows can be printed.
fn feed_rows(ctx: &Ctx) -> Option<(Vec<serde_json::Value>, bool)> {
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let root = &ctx.root;
    let path = root.join("work/feed/events.jsonl");
    let rows = if absent(&path) {
        Vec::new()
    } else {
        use careerbrew_setup::value::from_canon;
        vault_context()?
            .store()
            .read_jsonl(&path, false)
            .ok()?
            .iter()
            .map(from_canon)
            .collect()
    };
    if !rows.iter().all(printable_event) {
        return None;
    }
    make_dirs(root, &["work", "feed"])?;
    Some((rows, show))
}

/// The fields `work feed show` and `links` read: each one is one line.
fn printable_event(row: &serde_json::Value) -> bool {
    use serde_json::Value;
    let line = |v: &Value| v.as_str().is_some_and(|s| !s.contains(['\n', '\r']));
    let lines = |v: &Value| match v {
        Value::Null => true,
        Value::Array(items) => items.iter().all(line),
        _ => false,
    };
    ["id", "at", "triage", "source", "title"]
        .iter()
        .all(|key| line(&row[*key]))
        && careerbrew_vault::clock::aware_at(row["at"].as_str().unwrap_or("")).is_some()
        && lines(&row["links"])
        && lines(&row["team"])
        && row.get("agent_analysis").is_none_or(|a| {
            a["needs_user"].is_boolean() && line(&a["summary"]) && line(&a["project"])
        })
}

fn feed_show(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use careerbrew_feed::feed;
    let top = usize::try_from(args.int("top").unwrap_or(50)).ok()?;
    let (rows, show) = feed_rows(ctx)?;
    if rows.is_empty() {
        return done(say_text(NO_EVENTS, terms));
    }
    let settings = super::rust18::read_map_yaml(&ctx.root.join("settings.yaml"))?;
    if top == 0
        || settings
            .get("feed_ask_overdue_hours")
            .is_some_and(|hours| !hours.is_i64())
    {
        return None;
    }
    // The summary counts work hours in this zone. Python reports a zone that
    // cannot be read.
    careerbrew_career::when::zone(&careerbrew_career::clock::zone_name(&ctx.root)?).ok()?;
    let summary = feed::summary(&ctx.root, &rows).ok()?;
    let triage = ["act", "fyi", "noise", "mine"]
        .map(|key| format!("{key}={}", summary["triage"][key]))
        .join(", ");
    let sources = summary["sources"]
        .as_object()?
        .iter()
        .map(|(key, n)| (key.as_str(), n.to_string()))
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_iter()
        .map(|(key, n)| format!("{key}={n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = say_text(
        &format!(
            "work feed: {} event(s): {triage}; open asks={} ({} waiting over {} work hours); evidence={}; personal={} (kept out of evidence, the day log, project memory, and the PM update)",
            summary["events"],
            summary["open_asks"],
            summary["open_asks_overdue"],
            summary["overdue_hours"],
            summary["evidence"],
            summary["personal"],
        ),
        terms,
    );
    out.push_str(&say_text(&format!("by source: {sources}"), terms));
    for wrong in summary["wrong_hours"].as_array().into_iter().flatten() {
        let (key, used) = (wrong[0].as_str()?, wrong[1].as_str()?);
        out.push_str(&say_text(
            &format!("setting {key} is not HH:MM, so {used} is used (write it in quotes, for example \"{used}\")"),
            terms,
        ));
    }
    if !args.flag("show") {
        args.accept(&["open", "personal", "triage", "source"]); // Counts only.
        out.push_str(&say_text(
            "titles: careerbrew work feed show --show [--open] [--triage act] (to your terminal)",
            terms,
        ));
        return done(out);
    }
    if !show {
        args.accept(&["open", "personal", "triage", "source"]); // Counts only.
        out.push_str(&say_text(&format!("titles hidden: {HIDDEN}"), terms));
        return done(out);
    }
    let personal = args.flag("personal");
    let pick = if args.flag("open") {
        feed::open_asks(&ctx.root, Some(&rows), personal).ok()?
    } else {
        rows
    };
    let wanted = |key: &str, row: &serde_json::Value| {
        args.text(key)
            .filter(|want| !want.is_empty())
            .is_none_or(|want| row[key] == want)
    };
    let pick = pick
        .iter()
        .filter(|row| {
            (personal || !truthy_field(row, "personal"))
                && wanted("triage", row)
                && wanted("source", row)
        })
        .collect::<Vec<_>>();
    for row in &pick[pick.len().saturating_sub(top)..] {
        let text = |key: &str| row[key].as_str();
        let at: String = text("at")?.chars().take(16).collect();
        let mark = if truthy_field(row, "personal") {
            " personal"
        } else {
            ""
        };
        out.push_str(&say_text(
            &format!(
                "- {} [{}] {:<9} {}  ({}){mark}",
                at.replace('T', " "),
                text("triage")?,
                text("source")?,
                text("title")?,
                text("id")?,
            ),
            terms,
        ));
    }
    done(out)
}

/// `work feed links`: the kept events with links, and the links to research.
fn feed_links(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use careerbrew_feed::feed::needs_research;
    let top = usize::try_from(args.int("top").unwrap_or(50)).ok()?;
    let (rows, show) = feed_rows(ctx)?;
    let pending = args.flag("pending");
    let rows = rows
        .iter()
        .filter(|row| {
            if pending {
                !needs_research(row).is_empty()
            } else {
                row["links"]
                    .as_array()
                    .is_some_and(|links| !links.is_empty())
                    && row["triage"] != "noise"
                    && !truthy_field(row, "personal")
            }
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        let none = if pending {
            "no kept event with links to research"
        } else {
            "no kept event has links"
        };
        return done(say_text(none, terms));
    }
    if top == 0 {
        return None;
    }
    let open: usize = rows.iter().map(|row| needs_research(row).len()).sum();
    let mut out = say_text(
        &format!(
            "{} kept event(s) with links; {open} link(s) not researched yet",
            rows.len()
        ),
        terms,
    );
    for row in &rows[rows.len().saturating_sub(top)..] {
        let todo = needs_research(row);
        let team = row["team"]
            .as_array()
            .filter(|team| show && !team.is_empty())
            .map(|team| {
                let names = team.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>();
                format!("  team: {}", names.join(", "))
            })
            .unwrap_or_default();
        out.push_str(&say_text(
            &format!(
                "- {}  {} link(s), {} to research{team}",
                row["id"].as_str()?,
                row["links"].as_array().map_or(0, Vec::len),
                todo.len()
            ),
            terms,
        ));
        for url in todo.iter().filter(|_| show) {
            out.push_str(&say_text(&format!("    {url}"), terms));
        }
    }
    if !show {
        out.push_str(&say_text(&format!("links hidden: {HIDDEN}"), terms));
    }
    out.push_str(&say_text(
        "research one event: careerbrew work feed research <id> <file.json> (a list of {url, summary} or {url, opened: false, reason}, one per link)",
        terms,
    ));
    done(out)
}

/// Python's `row.get(key)` as a condition.
fn truthy_field(row: &serde_json::Value, key: &str) -> bool {
    careerbrew_career::truthy(row.get(key))
}

/// `work feed open` checks `may_show_business()` before it reads anything.
/// `work feed open <id>`: one event and its original text, for the owner.
fn open(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if !ctx.business_visibility()? {
        args.accept(&["id"]); // No item is opened.
        return super::said(done(format!("hidden: {HIDDEN}\n"))?, terms, Said::One);
    }
    // Python cannot print stored text where stdout is not UTF-8.
    if !super::unowned::utf8_stdout() {
        return None;
    }
    let id = args.text("id")?;
    let rows = careerbrew_feed::feed::load(&ctx.root).ok()?;
    let mut found = None;
    for row in &rows {
        if row.get("id")?.as_str()? == id {
            found = Some(row);
            break;
        }
    }
    let Some(row) = found else {
        let line = format!("no feed event {id} (see: careerbrew work feed show --show)");
        return done_code(super::say_text(&line, terms), 1);
    };
    let text = |key: &str| row.get(key)?.as_str();
    let personal = match row.get("personal") {
        None => false,
        Some(value) if value.is_null() => false,
        Some(value) => value.as_bool()?,
    };
    let head = format!(
        "{} [{} by {}] {} {}{}",
        text("at")?,
        text("triage")?,
        text("rule")?,
        text("source")?,
        text("title")?,
        if personal { " (personal)" } else { "" }
    );
    let originals = careerbrew_feed::feed::originals(&ctx.root).ok()?;
    let original = match originals.get(id).and_then(|row| row.get("text")) {
        Some(value) if !value.is_null() => value.as_str()?,
        _ => "",
    };
    let body = if original.is_empty() {
        "original no longer kept (older than feed_keep_days) or it had no text"
    } else {
        original
    };
    let mut out = super::say_text(&head, terms);
    out.push_str(&super::say_text(body, terms));
    done(out)
}

/// `serde_json::Value`, named through a public alias of a domain crate:
/// this crate does not depend on `serde_json` directly (a private copy of
/// the alias in `rust16`).
type Value = <<careerbrew_sources::connectors::Fetch<'static> as ReturnOf>::R as OkOf>::T;

trait ReturnOf {
    type R;
}

impl<R> ReturnOf for &'static mut dyn FnMut(&str) -> R {
    type R = R;
}

trait OkOf {
    type T;
}

impl<T, E> OkOf for Result<T, E> {
    type T = T;
}

/// One roster field as `team.load` keeps it: `str(value or "")`. None for
/// a value whose Python reading this module does not repeat (a number, a
/// list, ...).
fn field_value(value: Option<&Value>) -> Option<String> {
    match value {
        None => Some(String::new()),
        Some(value) if value.is_null() => Some(String::new()),
        Some(value) => value.as_str().map(str::to_owned),
    }
}

/// Which of `name`, `chat`, `email`, `login` each teammate has, as
/// `team.load` returns the roster, or None to refuse.
fn roster(root: &Path) -> Option<Vec<[String; 4]>> {
    let path = root.join("work/team.yaml");
    let meta = match std::fs::symlink_metadata(&path) {
        Err(_) => return Some(Vec::new()),
        Ok(meta) => meta,
    };
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if !meta.is_file() || (vault.store().encryption_enabled() && !vault.key_file.is_file()) {
        return None;
    }
    let data: Value =
        careerbrew_projects::read_yaml(root, "work/team.yaml", Default::default()).ok()?;
    let mut out = Vec::new();
    if data.is_null() {
        return Some(out);
    }
    let Some(team) = data
        .as_object()?
        .get("team")
        .filter(|value| !value.is_null())
    else {
        return Some(out);
    };
    for row in team.as_array()? {
        let Some(fields) = row.as_object() else {
            // `isinstance(r, dict)` skips it.
            continue;
        };
        let get = |key: &str| field_value(fields.get(key));
        let name = get("name")?;
        if name.is_empty() {
            continue;
        }
        out.push([name, get("chat")?, get("email")?, get("login")?]);
    }
    Some(out)
}

/// `work team list`: the roster where business data shows, else names hidden
/// and each field as true or false (`--json` is `json.dumps(..., indent=2)`).
fn team_list(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    let root = &ctx.root;
    let rows = roster(root)?;
    // A stream Python would not write as UTF-8 words the failure there.
    if show && !rows.iter().flatten().all(|text| printable(text)) && !super::unowned::utf8_stdout()
    {
        return None;
    }
    make_dirs(root, &["work"])?;
    const KEYS: [&str; 4] = ["name", "chat", "email", "login"];
    if args.flag("json") {
        if rows.is_empty() {
            return done("[]\n".to_owned());
        }
        let items = rows
            .iter()
            .map(|row| {
                let fields = KEYS
                    .iter()
                    .zip(row)
                    .map(|(key, value)| {
                        if !show {
                            return format!("    \"{key}\": {}", !value.is_empty());
                        }
                        let mut text = String::new();
                        crate::render::py_string(value, &mut text);
                        format!("    \"{key}\": {text}")
                    })
                    .collect::<Vec<_>>()
                    .join(",\n");
                format!("  {{\n{fields}\n  }}")
            })
            .collect::<Vec<_>>()
            .join(",\n");
        return done(format!("[\n{items}\n]\n"));
    }
    if rows.is_empty() {
        return done(super::say_text("no teammates yet: careerbrew work team add \"Sam Lee\" --chat U0SAM --login samlee --email sam@example.com", terms));
    }
    let say = |text: String| super::say_text(&text, terms);
    let mut out = say(format!("{} teammate(s)", rows.len()));
    for row in &rows {
        let ids = KEYS[1..]
            .iter()
            .zip(&row[1..])
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| {
                if show {
                    format!("{key} {value}")
                } else {
                    (*key).to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let ids = if ids.is_empty() {
            "name only".to_owned()
        } else {
            ids
        };
        let name = if show { &row[0] } else { "(name hidden)" };
        out.push_str(&say(format!("- {name}: {ids}")));
    }
    if !show {
        out.push_str(&say(format!("names hidden: {HIDDEN}")));
    }
    done(out)
}

// ---------- wave 4: work team add, remove and feed; work feed retriage, mark and research ----------

/// One event field: a lowercase id or an int, as `events.clean` keeps them.
#[derive(Clone, Copy)]
pub(super) enum Field<'a> {
    Id(&'a str),
    Int(usize),
    Num(f64),
    Bool(bool),
}

/// Appends one row as `events.emit` writes it: `ts`, `v` and the fields,
/// sorted by key, in `json.dumps(sort_keys=True)` form.
pub(super) fn emit(ctx: &Ctx, event: &str, fields: &[(&str, Field)]) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stamp = events::stamp(secs);
    let mut pairs: Vec<(&str, Field)> = vec![
        ("event", Field::Id(event)),
        ("ts", Field::Id(&stamp)),
        ("v", Field::Id(events::version())),
    ];
    pairs.extend_from_slice(fields);
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let mut line = String::from("{");
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            line.push_str(", ");
        }
        crate::render::py_string(key, &mut line);
        line.push_str(": ");
        match value {
            Field::Id(text) => crate::render::py_string(text, &mut line),
            Field::Int(n) => line.push_str(&n.to_string()),
            Field::Num(n) => line.push_str(&careerbrew_projects::python_float(*n)),
            Field::Bool(b) => line.push_str(&b.to_string()),
        }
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

/// `cli.main` on a caught error: one `cli.error` row, `error: <message>`,
/// exit 2, and no `cli.run` row. `class` is the lowercase class name.
pub(super) fn cli_error(ctx: &Ctx, command: &str, class: &str, message: &str) -> Option<Outcome> {
    emit(
        ctx,
        "cli.error",
        &[
            ("command", Field::Id(command)),
            ("error", Field::Id(class)),
            ("via", Field::Id(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// Printable ASCII only: Python's `str.split`, `lower` and `len` read it
/// as Rust does, and it prints the same under every locale.
fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
}

/// `" ".join(value.split())`.
fn one_line(value: &str) -> String {
    value
        .split(py_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The vault context, when it resolves the key path as Python's
/// `keyfile.key_path` does (as in `rust24`).
fn vault_context() -> Option<Context> {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return None;
    }
    if let Ok(key) = std::env::var("CAREERBREW_KEY_FILE") {
        if key.starts_with('~') && key != "~" && !key.starts_with("~/") {
            return None;
        }
    }
    Context::from_env().ok()
}

/// Python's truth value of a loaded value.
pub(super) fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) => !s.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
    }
}

/// The value under a string key; Err when the key repeats (an order
/// question this module does not answer).
fn map_get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Result<Option<&'a Canon>, ()> {
    let mut found = None;
    for (k, v) in pairs {
        if matches!(k, Canon::Str(s) if s == key) {
            if found.is_some() {
                return Err(());
            }
            found = Some(v);
        }
    }
    Ok(found)
}

const TEAM_KEYS: [&str; 4] = ["name", "chat", "email", "login"];

/// `team.load()`: `[{name, chat, email, login}]` as strings, or None for any
/// shape whose Python reading this module does not repeat (a value that is
/// not a string, a repeated key, a name `lower()` could read differently).
fn team_rows(store: &Store, root: &Path) -> Option<Vec<[String; 4]>> {
    let path = root.join("work/team.yaml");
    match std::fs::symlink_metadata(&path) {
        Err(_) => return Some(Vec::new()),
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    let data = store.read_yaml(&path, Canon::Map(Vec::new()), false).ok()?;
    let pairs = match &data {
        Canon::Map(pairs) => pairs.as_slice(),
        other if !truthy(other) => &[],
        _ => return None,
    };
    let items = match map_get(pairs, "team").ok()? {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items.as_slice(),
        Some(other) if !truthy(other) => return Some(Vec::new()),
        Some(_) => return None,
    };
    let mut out = Vec::new();
    for item in items {
        let Canon::Map(fields) = item else {
            // `isinstance(r, dict)` skips it.
            continue;
        };
        let mut row: [String; 4] = Default::default();
        for (slot, key) in row.iter_mut().zip(TEAM_KEYS) {
            *slot = match map_get(fields, key).ok()? {
                None | Some(Canon::Null) => String::new(),
                Some(Canon::Str(text)) => text.clone(),
                Some(_) => return None,
            };
        }
        if row[0].is_empty() {
            continue;
        }
        out.push(row);
    }
    Some(out)
}

/// `team._save(rows)`: the YAML text `store.write_yaml` writes, or None
/// when the writer cannot prove it identical.
fn team_yaml(rows: &[[String; 4]]) -> Option<String> {
    let items = rows
        .iter()
        .map(|row| {
            Canon::Map(
                TEAM_KEYS
                    .iter()
                    .zip(row)
                    .filter(|(_, value)| !value.is_empty())
                    .map(|(key, value)| (Canon::Str((*key).to_owned()), Canon::Str(value.clone())))
                    .collect(),
            )
        })
        .collect();
    crate::pyyaml::safe_dump(&Canon::Map(vec![(
        Canon::Str("team".to_owned()),
        Canon::List(items),
    )]))
}

/// True when `path` is absent or a plain file (a lock Python opens with
/// `open("a")`).
fn plain_or_absent(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(_) => true,
        Ok(meta) => meta.is_file(),
    }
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

/// `open(path, "a")` and close: an empty lock file when it was missing.
fn touch(path: &Path) -> Option<()> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
        .map(|_| ())
}

/// What a team writer needs before it touches anything: the vault, the
/// roster, and a plain lock path.
fn team_setup(ctx: &Ctx) -> Option<(Context, Vec<[String; 4]>)> {
    let root = &ctx.root;
    if !dirs_ok(root, &["work"]) || !plain_or_absent(&root.join("work/.team.lock")) {
        return None;
    }
    let vault = vault_context()?;
    let rows = team_rows(&vault.store(), root)?;
    Some((vault, rows))
}

fn team_change_error() -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: "error: could not update the team roster; check the roster before retrying\n"
            .into(),
        code: 2,
        emit_event: false,
    }
}

/// Recompute the edit from whichever roster is current under the team lock.
fn add_teammate(
    rows: &mut Vec<[String; 4]>,
    name: &str,
    given: &[String; 3],
) -> (usize, bool, bool) {
    let lower = careerbrew_career::py::lower(name);
    let found = rows
        .iter()
        .position(|row| careerbrew_career::py::lower(&row[0]) == lower);
    let added = found.is_none();
    let at = found.unwrap_or_else(|| {
        rows.push([name.to_owned(), String::new(), String::new(), String::new()]);
        rows.len() - 1
    });
    let before = rows[at].clone();
    for (i, value) in given.iter().enumerate() {
        if !value.is_empty() {
            rows[at][i + 1].clone_from(value);
        }
    }
    (at, added, added || rows[at] != before)
}

/// `team.FIELDS` a row has, as `cmd_work_team` lists them.
fn ids_of(row: &[String; 4]) -> String {
    let ids = ["chat", "email", "login"]
        .iter()
        .zip(&row[1..])
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, _)| *key)
        .collect::<Vec<_>>()
        .join(", ");
    if ids.is_empty() {
        "a name only".to_owned()
    } else {
        ids
    }
}

/// `work team add NAME [--chat] [--email] [--login]`:
/// its `TeamError` lines in any folder; a change only when the feed
/// has nothing to retriage.
fn team_add(args: &Parsed, ctx: &Ctx, show_name: bool) -> Option<Outcome> {
    let raw = [
        args.text("name")?,
        args.text("chat").unwrap_or(""),
        args.text("email").unwrap_or(""),
        args.text("login").unwrap_or(""),
    ];
    let error = |message: &str| cli_error(ctx, "work.team", "teamerror", message);
    let name = one_line(raw[0]);
    if name.chars().count() > 80 {
        return error("a name is at most 80 characters");
    }
    if name.is_empty() {
        return error(
            "a teammate needs a name (fix: careerbrew work team add \"Sam Lee\" --chat U0SAM)",
        );
    }
    let mut given: [String; 3] = Default::default();
    for (i, what) in ["--chat", "--email", "--login"].iter().enumerate() {
        let value = one_line(raw[i + 1]);
        if value.chars().count() > 120 {
            return error(&format!("{what} is at most 120 characters"));
        }
        given[i] = value;
    }
    given[1] = careerbrew_career::py::lower(&given[1]);
    given[2] = given[2].trim_start_matches('@').to_owned();
    let chat = given[0].as_bytes();
    if !chat.is_empty()
        && !(matches!(chat[0], b'U' | b'W')
            && (3..=31).contains(&chat.len())
            && chat[1..]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
    {
        return error(
            "--chat is a Slack user id such as U0SAM (Slack: the person's profile, More, Copy member ID)",
        );
    }
    if !given[1].is_empty() && !given[1].contains('@') {
        return error(&format!(
            "--email {} is not an email address",
            careerbrew_career::py::repr(&given[1])
        ));
    }
    if show_name && !name.is_ascii() && !super::unowned::utf8_stdout() {
        return None;
    }
    let (vault, rows_before) = team_setup(ctx)?;
    let store = vault.store();
    let mut planned = rows_before.clone();
    if add_teammate(&mut planned, &name, &given).2 {
        retriage_ready(ctx)?;
        team_yaml(&planned)?;
    }
    let Ok(lock) = careerbrew_vault::lock::acquire_exact(&ctx.root.join("work/.team.lock")) else {
        return Some(team_change_error());
    };
    let Some(mut rows) = team_rows(&store, &ctx.root) else {
        return Some(team_change_error());
    };
    let (at, added, changed) = add_teammate(&mut rows, &name, &given);
    if changed {
        let Some(text) = team_yaml(&rows).filter(|_| retriage_ready(ctx).is_some()) else {
            return Some(team_change_error());
        };
        if store
            .write_text(&ctx.root.join("work/team.yaml"), &text)
            .is_err()
        {
            return Some(team_change_error());
        }
    }
    drop(lock);
    emit(
        ctx,
        "work.team",
        &[
            ("action", Field::Id(if added { "add" } else { "set" })),
            ("count", Field::Int(rows.len())),
            ("status", Field::Id("ok")),
        ],
    );
    let ids = ids_of(&rows[at]);
    let moved = if changed {
        match retriage_after_team_write(ctx) {
            Ok(count) => format!("feed events retriaged: {count} changed"),
            Err(error) => return Some(error),
        }
    } else {
        "no change".to_owned()
    };
    let shown = if show_name {
        rows[at][0].as_str()
    } else {
        "a teammate"
    };
    done(format!("on your team: {shown} ({ids}); {moved}\n"))
}

/// `work team remove NAME`: the "not on your team" error in any folder; a
/// removal only when the feed has nothing to retriage.
fn team_remove(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let given = args.text("name")?;
    let name = careerbrew_career::py::lower(&one_line(given));
    let (vault, before) = team_setup(ctx)?;
    let store = vault.store();
    let matches = |row: &[String; 4]| careerbrew_career::py::lower(&row[0]) == name;
    if before.iter().any(matches) {
        retriage_ready(ctx)?;
    }
    let Ok(lock) = careerbrew_vault::lock::acquire_exact(&ctx.root.join("work/.team.lock")) else {
        return Some(team_change_error());
    };
    let Some(mut rows) = team_rows(&store, &ctx.root) else {
        return Some(team_change_error());
    };
    let count = rows.len();
    rows.retain(|row| !matches(row));
    if rows.len() == count {
        return cli_error(
            ctx,
            "work.team",
            "teamerror",
            &format!(
                "that name is not on your team ({count} teammate(s); see: careerbrew work team list)",
            ),
        );
    }
    let Some(text) = team_yaml(&rows).filter(|_| retriage_ready(ctx).is_some()) else {
        return Some(team_change_error());
    };
    if store
        .write_text(&ctx.root.join("work/team.yaml"), &text)
        .is_err()
    {
        return Some(team_change_error());
    }
    drop(lock);
    emit(
        ctx,
        "work.team",
        &[
            ("action", Field::Id("remove")),
            ("count", Field::Int(rows.len())),
            ("status", Field::Id("ok")),
        ],
    );
    let changed = match retriage_after_team_write(ctx) {
        Ok(changed) => changed,
        Err(error) => return Some(error),
    };
    done(format!(
        "removed from your team; feed events retriaged: {changed} changed\n"
    ))
}

/// Validate feed input before a roster edit or a direct retriage.
fn retriage_ready(ctx: &Ctx) -> Option<()> {
    use super::rust14::{event_version_ok, get, read_yaml, string};
    use careerbrew_feed::feed;
    let root = &ctx.root;
    let context = vault_context()?;
    let store = context.store();
    team_rows(&store, root)?;
    if !event_version_ok()
        || !dirs_ok(root, &["work", "feed"])
        || !plain_or_absent(&feed::feed_dir(root).join(".lock"))
    {
        return None;
    }
    let rules = read_yaml(root, "work/feed-rules.yaml")?;
    if !matches!(get(&rules, "rules"), None | Some(Canon::List(_))) {
        return None;
    }
    feed::rules(root).ok()?;
    for path in [feed::events_path(root), feed::originals_path(root)] {
        if !plain_or_absent(&path) {
            return None;
        }
        for row in store.read_jsonl(&path, false).ok()? {
            string(&row, "id")?;
            string(&row, "at")?;
            for key in ["text", "origin", "ask_mark", "ask_marked_at"] {
                if !matches!(get(&row, key), None | Some(Canon::Str(_))) {
                    return None;
                }
            }
            if !matches!(get(&row, "marked"), None | Some(Canon::Bool(_))) {
                return None;
            }
        }
    }
    Some(())
}

/// Re-run rules on retained originals. The library reads the latest rows
/// under the feed lock and preserves manual decisions and agent reviews.
fn feed_retriage(ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_feed::feed;
    retriage_ready(ctx)?;
    let root = &ctx.root;
    make_dirs(root, &["work", "feed"])?;
    match feed::retriage(root) {
        Ok(stats) => done(format!(
            "triaged {} event(s) with kept originals again: {} changed\n",
            stats["events"], stats["changed"]
        )),
        Err(e) => cli_error(ctx, "work.feed", &e.class.to_ascii_lowercase(), &e.message),
    }
}

fn retriage_after_team_write(ctx: &Ctx) -> Result<u64, Outcome> {
    let failure = || {
        Outcome {
        stdout: String::new(),
        stderr: "error: roster saved, but feed retriage could not finish. Run careerbrew work feed retriage after checking the feed files.\n".into(),
        code: 2,
        emit_event: false,
    }
    };
    let root = &ctx.root;
    make_dirs(root, &["work", "feed"]).ok_or_else(failure)?;
    careerbrew_feed::feed::retriage(root)
        .ok()
        .and_then(|stats| stats["changed"].as_u64())
        .ok_or_else(failure)
}

/// True for a `CAREERBREW_NOW` that `datetime.fromisoformat` reads (or none):
/// `YYYY-MM-DDTHH:MM[:SS]` with no zone, `Z` or `+HH:MM`, in range.
fn clock_ok() -> bool {
    let Ok(value) = careerbrew_vault::clock::read() else {
        return true;
    };
    if value.is_empty() {
        return true;
    }
    let b = value.as_bytes();
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = b.get(range)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    let body = || -> Option<usize> {
        let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
        let (hour, minute) = (num(11..13)?, num(14..16)?);
        if b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' {
            return None;
        }
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        if year < 1000 || day == 0 || day > days || hour > 23 || minute > 59 {
            return None;
        }
        if b.get(16) == Some(&b':') {
            if num(17..19)? > 59 {
                return None;
            }
            return Some(19);
        }
        Some(16)
    };
    let Some(at) = body() else {
        return false;
    };
    match &b[at..] {
        b"" | b"Z" => true,
        [b'+' | b'-', h1, h2, b':', m1, m2] => {
            [h1, h2, m1, m2].iter().all(|c| c.is_ascii_digit())
                && (h1 - b'0') * 10 + (h2 - b'0') < 24
                && (m1 - b'0') * 10 + (m2 - b'0') < 60
        }
        _ => false,
    }
}

/// Each displayed event and research entry is one Python `say` call.
fn team_feed(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use careerbrew_feed::{cli, feed};
    use serde_json::Value;
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let root = &ctx.root;
    let days = args.int("days")?;
    let top = args.int("top")?;
    if !(-3650..=3650).contains(&days) || !clock_ok() || !dirs_ok(root, &["work", "feed"]) {
        return None;
    }
    super::rust18::zone_file_name(ctx)?;
    let settings = super::rust18::peek_map_yaml(&root.join("settings.yaml"))?;
    let layers = ctx.team_layers()?;
    let defaults = layers
        .get("project_priority")
        .map(|(value, _)| careerbrew_setup::value::from_canon(value));
    let priority = settings.get("project_priority").or(defaults.as_ref());
    if let Some(priority) = priority {
        if !priority.as_array()?.iter().all(Value::is_string) {
            return None;
        }
    }
    let empty = format!("no kept teammate events in the last {days} day(s) (add teammates: careerbrew work team add \"<name>\" --chat <id>)");
    let path = feed::events_path(root);
    let none_yet = absent(&path);
    if none_yet && absent(&root.join("work/projects.yaml")) {
        make_dirs(root, &["work", "feed"])?;
        return done(say_text(&empty, terms));
    }
    if !plain_or_absent(&path) || !super::rust14::context_ok(ctx) {
        return None;
    }
    let projects = super::rust18::peek_map_yaml(&root.join("work/projects.yaml"))?;
    if let Some(records) = projects.get("projects") {
        for project in records.as_object()?.values() {
            project.as_object()?;
            if let Some(sources) = project.get("sources") {
                if !sources.as_array()?.iter().all(Value::is_object) {
                    return None;
                }
            }
        }
    }
    // With projects but no events, Python still reads the projects first.
    if none_yet {
        make_dirs(root, &["work", "feed"])?;
        return done(say_text(&empty, terms));
    }
    for row in vault_context()?.store().read_jsonl(&path, false).ok()? {
        super::rust14::string(&row, "id")?;
        super::rust14::string(&row, "at")?;
        for key in ["team", "links", "research"] {
            if !matches!(super::rust14::get(&row, key), None | Some(Canon::List(_))) {
                return None;
            }
        }
    }
    let priorities = priority
        .map(careerbrew_projects::project_priority::entries_from)
        .unwrap_or_default();
    let rows = cli::team_feed_rows_with_priorities(root, days, &priorities).ok()?;
    if rows.is_empty() {
        return done(say_text(&empty, terms));
    }
    let mut out = say_text(&cli::team_feed_summary(&rows, days), terms);
    if !show {
        out.push_str(&say_text(&format!("titles hidden: {HIDDEN}"), terms));
        return done(out);
    }
    let limit = if top < 0 {
        rows.len().saturating_sub(top.unsigned_abs() as usize)
    } else {
        top as usize
    };
    let names = |values: &Value| -> Option<String> {
        Some(
            values
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?
                .join(", "),
        )
    };
    for row in rows.iter().take(limit) {
        let at = row["at"]
            .as_str()?
            .chars()
            .take(16)
            .collect::<String>()
            .replace('T', " ");
        let team = names(&row["team"])?;
        let projects = names(&row["projects"])?;
        let label = if projects.is_empty() {
            "no project"
        } else {
            projects.as_str()
        };
        let line = format!(
            "- {at} {team}: {}  [{label}]  ({})",
            row["title"].as_str()?,
            row["id"].as_str()?
        );
        out.push_str(&say_text(&line, terms));
        for entry in row["research"].as_array().into_iter().flatten() {
            let note = if entry["opened"].as_bool()? {
                entry["summary"].as_str()?.to_owned()
            } else {
                format!("not opened: {}", entry["reason"].as_str()?)
            };
            out.push_str(&say_text(
                &format!("    {}: {note}", entry["url"].as_str()?),
                terms,
            ));
        }
        for url in row["to_research"].as_array()? {
            out.push_str(&say_text(
                &format!("    {}: not researched yet", url.as_str()?),
                terms,
            ));
        }
    }
    done(out)
}

/// True when `feed._locked()` can be taken and finds no events file.
fn feed_lock_no_events(root: &Path) -> bool {
    dirs_ok(root, &["work", "feed"])
        && absent(&root.join("work/feed/events.jsonl"))
        && plain_or_absent(&root.join("work/feed/.lock"))
}

/// A missing feed has no matching ID. Otherwise re-read under the feed lock.
fn feed_mark(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let value = args.text("value")?;
    let root = &ctx.root;
    if !printable(id) {
        return None;
    }
    let events = careerbrew_feed::feed::events_path(root);
    if !absent(&events) {
        if !dirs_ok(root, &["work", "feed"])
            || !plain_or_absent(&events)
            || !plain_or_absent(&root.join("work/feed/.lock"))
        {
            return None;
        }
        return mark_existing(ctx, id, value);
    }
    if !feed_lock_no_events(root) {
        return None;
    }
    make_dirs(root, &["work", "feed"])?;
    touch(&root.join("work/feed/.lock"))?;
    cli_error(
        ctx,
        "work.feed",
        "feederror",
        &format!("no feed event {id} (see: careerbrew work feed show --show)"),
    )
}

fn mark_existing(ctx: &Ctx, id: &str, value: &str) -> Option<Outcome> {
    use super::rust14::{context_ok, get, read_json, string};
    use careerbrew_feed::feed;
    use careerbrew_memory::memory_sync;
    let root = &ctx.root;
    let context = Context::from_env().ok()?;
    let store = context.store();
    let rows = store.read_jsonl(&feed::events_path(root), false).ok()?;
    for row in &rows {
        string(row, "id")?;
        string(row, "at")?;
    }
    let personal = value == "personal";
    if personal {
        store
            .read_jsonl(&root.join("work/evidence.jsonl"), false)
            .ok()?;
        let state = read_json(root, "work/memory-sync.json")?;
        if !matches!(state, Canon::Map(_))
            || !matches!(get(&state, "files"), None | Some(Canon::Map(_)))
        {
            return None;
        }
        super::rust14::read_yaml(root, "settings.yaml")?;
    }
    let reason = match value {
        "ask" => "an open ask again",
        "not-ask" | "done" => {
            if !context_ok(ctx) {
                return None;
            }
            if value == "done" {
                "done elsewhere: it leaves your open asks"
            } else {
                "not an ask: it leaves your open asks"
            }
        }
        "personal" => {
            "personal: kept out of evidence, the day log, project memory, and the PM update"
        }
        "work" => "work: counts as work again",
        _ => return None,
    };

    // Both kinds re-read the feed under the same lock. No Python retry
    // after this point, even if evidence or memory cleanup fails.
    let mut line = format!("{id}: {reason}");
    let error = |class: &str, message: &str| {
        cli_error(ctx, "work.feed", &class.to_ascii_lowercase(), message)
    };
    if matches!(value, "ask" | "not-ask" | "done") {
        if let Err(e) = feed::mark_ask(root, id, value) {
            return error(e.class, &e.message);
        }
        if value != "ask" {
            line.push_str(&format!(" (undo: careerbrew work feed mark {id} ask)"));
        }
        emit(
            ctx,
            "work.feed.mark",
            &[
                (
                    "action",
                    Field::Id(match value {
                        "ask" => "ask",
                        "not-ask" => "not-ask",
                        _ => "done",
                    }),
                ),
                ("status", Field::Id("ok")),
            ],
        );
    } else {
        if let Err(e) = feed::mark_personal(root, id, personal) {
            return error(e.class, &e.message);
        }
        let mut dropped = 0;
        if personal {
            let mut ids = memory_sync::aliases(id);
            ids.insert(id.to_owned());
            dropped = match careerbrew_career::evidence::forget(&ids) {
                Ok(n) => n,
                Err(e) => return error(e.class, &e.message),
            };
            if dropped > 0 {
                line.push_str(&format!("; {dropped} evidence row(s) removed"));
            }
            let Ok((removed, left)) = memory_sync::forget_reporting(root, &ids) else {
                return error("oserror", "could not remove project memory notes");
            };
            for note in left {
                line.push_str(&match note {
                    memory_sync::KeptNote::ReviewCopy(message) => format!(". {message}"),
                    memory_sync::KeptNote::NotUtf8(file) => format!(
                        "; {file} is not UTF-8 text, so it was left as it is: save it as UTF-8 and mark the event again"
                    ),
                    memory_sync::KeptNote::MultipleMatches(file) => format!(
                        "; {file} has multiple matching lines. Review the copies and mark the event again"
                    ),
                    memory_sync::KeptNote::Unchanged(file) => format!(
                        ". Could not remove the note from {file}. Check the file and mark the event again"
                    ),
                });
            }
            if removed > 0 {
                emit(
                    ctx,
                    "work.memory.forget",
                    &[
                        ("status", Field::Id("ok")),
                        ("dropped", Field::Int(removed)),
                    ],
                );
                line.push_str(&format!("; {removed} project memory note(s) removed"));
            }
        }
        emit(
            ctx,
            "work.feed.mark",
            &[
                ("status", Field::Id("ok")),
                ("personal", Field::Bool(personal)),
                ("dropped", Field::Int(dropped)),
            ],
        );
    }
    done(format!("{line}\n"))
}

const NOT_JSON: &str =
    "not JSON: research is a list of {url, summary} or {url, opened: false, reason}, one per link\n";
const NOT_A_LIST: &str =
    "research is a JSON list: one {url, summary} or {url, opened: false, reason} per link";

/// `work feed research ID FILE`: `cmd_work_feed` and `feed.research`.
fn feed_research(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let root = &ctx.root;
    if !printable(id) {
        return None;
    }
    let text = match read_feed_input(args.text("file")?)? {
        Ok(text) => text,
        Err(message) => return cli_error(ctx, "work.feed", "filenotfounderror", &message),
    };
    match python_json(&text) {
        PyJson::Rejects => return done_code(NOT_JSON.to_owned(), 2),
        PyJson::Unknown => return None,
        PyJson::Reads => {}
    }
    // A text the reader rejects is still JSON to Python: refuse it.
    let entries = careerbrew_vault::json_yaml::json_read(&text).ok()?;
    let entries = match &entries {
        Canon::List(items) if !items.is_empty() => items,
        _ => return cli_error(ctx, "work.feed", "feederror", NOT_A_LIST),
    };
    let unknown = format!("no feed event {id} (see: careerbrew work feed links)");
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let path = root.join("work/feed/events.jsonl");
    let lock_path = path.with_file_name(".lock");
    if !dirs_ok(root, &["work", "feed"]) || !plain_or_absent(&path) || !plain_or_absent(&lock_path)
    {
        return None;
    }
    let prepare = || {
        let rows = store.read_jsonl(&path, false).ok()?;
        prepare_research(id, rows, entries, &unknown)
    };
    let _ = prepare()?;
    let failed = "could not update feed research; check the saved feed before retrying";
    match careerbrew_vault::lock::with_lock(&path, || {
        let Some(result) = prepare() else {
            return cli_error(ctx, "work.feed", "feederror", failed);
        };
        let (rows, count, opened) = match result {
            Ok(plan) => plan,
            Err(message) => return cli_error(ctx, "work.feed", "feederror", &message),
        };
        if store.write_jsonl(&path, &rows).is_err() {
            return cli_error(ctx, "work.feed", "feederror", failed);
        }
        emit(
            ctx,
            "work.feed.research",
            &[
                ("status", Field::Id("ok")),
                ("count", Field::Int(count)),
                ("opened", Field::Int(opened)),
            ],
        );
        done(format!(
            "{id}: {count} link(s) researched ({opened} opened, {} not opened, with the reason)\n",
            count - opened
        ))
    }) {
        Ok(result) => result,
        Err(_) => cli_error(ctx, "work.feed", "feederror", failed),
    }
}

type ResearchPlan = (Vec<Canon>, usize, usize);

fn prepare_research(
    id: &str,
    rows: Vec<Canon>,
    entries: &[Canon],
    unknown: &str,
) -> Option<Result<ResearchPlan, String>> {
    // Python keys the rows by id and sorts them by (at, id).
    let mut keyed = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for row in rows {
        let at = cstr(&row, "at")?.to_owned();
        let Some(id) = cstr(&row, "id") else {
            // An ID that is not text is read by Python: not a missing one.
            let absent = matches!(&row, Canon::Map(pairs)
                if !pairs.iter().any(|(key, _)| matches!(key, Canon::Str(k) if k == "id")));
            if absent {
                return blame("rows have missing IDs or duplicate IDs");
            }
            return None;
        };
        let key = (at, id.to_owned());
        if !ids.insert(key.1.clone()) {
            return blame("rows have missing IDs or duplicate IDs");
        }
        keyed.push((key, row));
    }
    let Some((_, row)) = keyed.iter_mut().find(|(key, _)| key.1 == id) else {
        return Some(Err(unknown.to_owned()));
    };
    let out = match researched(id, row, entries)? {
        Ok(out) => out,
        Err(message) => return Some(Err(message)),
    };
    let opened = out
        .iter()
        .filter(|e| matches!(super::rust14::get(e, "opened"), Some(Canon::Bool(true))))
        .count();
    let count = out.len();
    let Canon::Map(fields) = row else {
        return None;
    };
    set_key(fields, "research", Canon::List(out));
    keyed.sort_by(|(a, _), (b, _)| a.cmp(b));
    Some(Ok((
        keyed.into_iter().map(|(_, row)| row).collect(),
        count,
        opened,
    )))
}

/// The checks of `feed.research` on one event: the rows it stores, or the
/// `FeedError` text. None for a shape where Python's answer is not certain.
fn researched(id: &str, row: &Canon, entries: &[Canon]) -> Option<Result<Vec<Canon>, String>> {
    let Canon::Map(fields) = row else {
        return None;
    };
    let value = |key| map_get(fields, key).ok().map(|v| v.filter(|v| truthy(v)));
    let personal = value("personal")?.is_some();
    let noise = matches!(super::rust14::get(row, "triage"), Some(Canon::Str(s)) if s == "noise");
    if noise || personal {
        let kind = if personal { "personal" } else { "noise" };
        return Some(Err(format!(
            "{id} is {kind}: only kept events are researched (see: careerbrew work feed links --pending)"
        )));
    }
    let have: Vec<&str> = match value("links")? {
        None => Vec::new(),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(s) => Some(s.as_str()),
                _ => None,
            })
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };
    let split = |text: &str| {
        text.split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out: Vec<Canon> = Vec::new();
    let mut urls: Vec<String> = Vec::new();
    for (n, entry) in entries.iter().enumerate() {
        let n = n + 1;
        let not_a_link = format!(
            "entry {n}: url must be one of this event's links (see: careerbrew work feed links)"
        );
        let Canon::Map(entry) = entry else {
            return Some(Err(not_a_link));
        };
        // `str(e.get(key) or "")`: only a text or a falsy value is certain.
        let text = |key| match map_get(entry, key).ok()? {
            Some(Canon::Str(s)) => Some(s.as_str()),
            Some(other) if truthy(other) => None,
            _ => Some(""),
        };
        let url = text("url")?;
        if !have.contains(&url) {
            return Some(Err(not_a_link));
        }
        if urls.iter().any(|seen| seen == url) {
            return Some(Err(format!(
                "entry {n}: the same link twice; one entry per link"
            )));
        }
        urls.push(url.to_owned());
        let closed = matches!(map_get(entry, "opened").ok()?, Some(Canon::Bool(false)));
        let (key, value) = if closed {
            let reason = split(text("reason")?);
            if reason.is_empty() || reason.chars().count() > 120 {
                return Some(Err(format!(
                    "entry {n}: opened: false needs a reason of at most 120 characters (a sign-in page, say)"
                )));
            }
            ("reason", reason)
        } else {
            let summary = text("summary")?;
            let trimmed = summary
                .trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c));
            if trimmed.is_empty() || trimmed.contains('\n') || summary.chars().count() > 200 {
                return Some(Err(format!(
                    "entry {n}: summary is one line of at most 200 characters, or set opened: false with a reason"
                )));
            }
            ("summary", split(summary))
        };
        out.push(Canon::Map(vec![
            (Canon::Str("url".into()), Canon::Str(url.to_owned())),
            (Canon::Str("opened".into()), Canon::Bool(!closed)),
            (Canon::Str(key.into()), Canon::Str(value)),
        ]));
    }
    let missing: Vec<String> = have
        .iter()
        .enumerate()
        .filter(|(_, link)| !urls.iter().any(|url| url == *link))
        .map(|(n, _)| (n + 1).to_string())
        .collect();
    if !missing.is_empty() {
        return Some(Err(format!(
            "refused: {} link(s) not researched (link {} of {}; see: careerbrew work feed links --pending) (fix: add a summary, or opened: false with a reason, for each)",
            missing.len(),
            missing.join(", "),
            have.len()
        )));
    }
    Some(Ok(out))
}

/// What Python's `json.loads` does with a text.
pub(super) enum PyJson {
    Reads,
    Rejects,
    /// Too deep or a very long integer: Python raises another error, or not.
    Unknown,
}

/// The grammar of `json.loads`, with no values built.
pub(super) fn python_json(text: &str) -> PyJson {
    fn space(b: &[u8], at: &mut usize) {
        while matches!(b.get(*at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            *at += 1;
        }
    }
    fn digits(b: &[u8], at: &mut usize) -> usize {
        let start = *at;
        while b.get(*at).is_some_and(u8::is_ascii_digit) {
            *at += 1;
        }
        *at - start
    }
    fn string(b: &[u8], at: &mut usize) -> Result<(), PyJson> {
        if b.get(*at) != Some(&b'"') {
            return Err(PyJson::Rejects);
        }
        *at += 1;
        loop {
            match b.get(*at) {
                Some(b'"') => break,
                Some(b'\\') => match b.get(*at + 1) {
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => *at += 2,
                    Some(b'u')
                        if b.get(*at + 2..*at + 6)
                            .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) =>
                    {
                        *at += 6;
                    }
                    _ => return Err(PyJson::Rejects),
                },
                Some(byte) if *byte >= 0x20 => *at += 1,
                _ => return Err(PyJson::Rejects),
            }
        }
        *at += 1;
        Ok(())
    }
    fn value(b: &[u8], at: &mut usize, depth: usize) -> Result<(), PyJson> {
        if depth > 500 {
            return Err(PyJson::Unknown);
        }
        for word in ["null", "true", "false", "NaN", "Infinity", "-Infinity"] {
            if b[*at..].starts_with(word.as_bytes()) {
                *at += word.len();
                return Ok(());
            }
        }
        match b.get(*at) {
            Some(b'"') => string(b, at),
            Some(&open @ (b'{' | b'[')) => {
                let close = if open == b'{' { b'}' } else { b']' };
                *at += 1;
                space(b, at);
                if b.get(*at) == Some(&close) {
                    *at += 1;
                    return Ok(());
                }
                loop {
                    if open == b'{' {
                        string(b, at)?;
                        space(b, at);
                        if b.get(*at) != Some(&b':') {
                            return Err(PyJson::Rejects);
                        }
                        *at += 1;
                        space(b, at);
                    }
                    value(b, at, depth + 1)?;
                    space(b, at);
                    match b.get(*at) {
                        Some(b',') => *at += 1,
                        Some(byte) if *byte == close => break,
                        _ => return Err(PyJson::Rejects),
                    }
                    space(b, at);
                }
                *at += 1;
                Ok(())
            }
            _ => {
                if b.get(*at) == Some(&b'-') {
                    *at += 1;
                }
                let zero = b.get(*at) == Some(&b'0');
                let whole = if zero {
                    *at += 1;
                    1
                } else {
                    digits(b, at)
                };
                if whole == 0 {
                    return Err(PyJson::Rejects);
                }
                let mut float = false;
                let mut end = *at;
                if b.get(end) == Some(&b'.') {
                    end += 1;
                    if digits(b, &mut end) > 0 {
                        *at = end;
                        float = true;
                    }
                }
                let mut end = *at;
                if matches!(b.get(end), Some(b'e' | b'E')) {
                    end += 1;
                    if matches!(b.get(end), Some(b'+' | b'-')) {
                        end += 1;
                    }
                    if digits(b, &mut end) > 0 {
                        *at = end;
                        float = true;
                    }
                }
                if !float && whole > 4000 {
                    return Err(PyJson::Unknown);
                }
                Ok(())
            }
        }
    }
    let b = text.as_bytes();
    let mut at = 0;
    space(b, &mut at);
    if let Err(stop) = value(b, &mut at, 0) {
        return stop;
    }
    space(b, &mut at);
    if at == b.len() {
        PyJson::Reads
    } else {
        PyJson::Rejects
    }
}

// ---------- wave 7: the FeedError lines of work feed add, transcript and cycle ----------

const NO_TOOL_MAP: &str = "no tool map (fix: careerbrew config set feed_tool_sources 'mcp__chat__*=chat, mcp__tickets__*=tickets')";
const NO_TRANSCRIPT: &str =
    "the transcript file does not exist (fix: pass the session's .jsonl file)";
const NO_REQUIRED: &str =
    "no required sources (fix: --require slack,jira,mail, or careerbrew config set feed_tool_sources)";
const LINE_FIX: &str = "(fix: one JSON object per line with id, at, and title)";

/// How many entries `config.get("feed_tool_sources")` has. Python reads a
/// list of `glob=source` texts, and takes no setting or an empty value.
fn tool_sources(store: &Store, root: &Path) -> Result<usize, Stop> {
    let file = "settings.yaml";
    let data = load(store, root, file)?.unwrap_or_default();
    if filled(&data) && !data.is_object() {
        return damaged(file, "does not hold a mapping");
    }
    let Some(value) = data.get("feed_tool_sources") else {
        return Ok(0);
    };
    match value.as_array() {
        Some(items)
            if items
                .iter()
                .all(|item| item.as_str().is_some_and(|item| item.contains('='))) =>
        {
            Ok(items.len())
        }
        // Python iterates an empty text into no pairs.
        _ if value.as_str() == Some("") => Ok(0),
        // It reads each key of a mapping as `glob=source`.
        _ if value
            .as_object()
            .is_some_and(|keys| keys.keys().all(|key| key.contains('='))) =>
        {
            Ok(value.as_object().map_or(0, serde_json::Map::len))
        }
        _ => damaged(
            file,
            "key feed_tool_sources is not a list of glob=source texts",
        ),
    }
}

fn tool_source_count(root: &Path) -> Option<usize> {
    let context = vault_context()?;
    tool_sources(&context.store(), root).ok()
}

/// `team.load`, which Python calls in `feed.ingest`. It takes
/// any `str()` of a value, and no rows from a mapping or a text.
fn team_stop(store: &Store, root: &Path) -> Result<(), Stop> {
    let file = "work/team.yaml";
    let data = load(store, root, file)?.unwrap_or_default();
    if filled(&data) && !data.is_object() {
        return damaged(file, "does not hold a mapping");
    }
    let Some(team) = data.get("team").filter(|team| filled(team)) else {
        return Ok(());
    };
    match team {
        serde_json::Value::Object(_) | serde_json::Value::String(_) => Ok(()),
        serde_json::Value::Array(rows) => {
            for (i, row) in rows.iter().enumerate() {
                for key in TEAM_KEYS {
                    if unhashable(&row[key]) {
                        let (text, sealed) =
                            super::rust12::file_text(store, root, file)?.unwrap_or_default();
                        let line = if sealed {
                            None
                        } else {
                            careerbrew_vault::damaged::line_of(
                                &text,
                                "yaml",
                                &["team", &i.to_string(), key],
                            )
                        };
                        let place =
                            line.map_or_else(|| format!("item {}", i + 1), |n| format!("line {n}"));
                        return Err(Stop::Repair(careerbrew_vault::damaged::message(
                            file,
                            &place,
                            &format!("key {key} needs text"),
                            &format!("write {key} as a quoted string"),
                        )));
                    }
                }
            }
            Ok(())
        }
        _ => damaged(file, "key team is not a list"),
    }
}

/// The saved feed files `ready` will not take. It also refuses for other
/// reasons: then nothing is found here and the command is handed over.
fn saved_stop(store: &Store, root: &Path) -> Result<(), Stop> {
    let relative = |path: std::path::PathBuf| {
        let path = path.strip_prefix(root).map_err(|_| Stop::HandOver)?;
        Ok::<_, Stop>(path.to_string_lossy().into_owned())
    };
    let cycle = relative(careerbrew_feed::feed::cycle_path(root))?;
    if load(store, root, &cycle)?.is_some_and(|value| filled(&value) && !value.is_object()) {
        return damaged(&cycle, "does not hold a JSON object");
    }
    for file in ["live-sources", "feed-rules"] {
        load(store, root, &format!("work/{file}.yaml"))?;
    }
    use careerbrew_feed::feed::{events_path, originals_path};
    for file in [events_path(root), originals_path(root)] {
        let file = relative(file)?;
        rows(store, root, &file)?;
    }
    Ok(())
}

fn feed_file(name: &str) -> Option<std::path::PathBuf> {
    if name.is_empty() || name == "-" {
        return None;
    }
    if crate::events::expand_user(name, Some("/".into())).is_none() {
        if crate::events::own_shorthand(name) {
            return None;
        }
        return blame("names another user's home directory");
    }
    crate::events::expand_user(name, std::env::var("HOME").ok()).map(Into::into)
}

pub(super) fn read_feed_input(name: &str) -> Option<Result<String, String>> {
    if name == "-" {
        return super::stdin_text().map(Ok);
    }
    let path = feed_file(name)?;
    let path = super::pathlib_str(path.to_str()?);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => std::fs::read_to_string(path).ok().map(Ok),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Err(format!(
            "[Errno 2] No such file or directory: {}",
            careerbrew_policy::approvals::py_repr(&path)
        ))),
        _ => None,
    }
}

/// Whether the values of one feed rule have the types Python's `_check_rule`
/// takes. The name is left to the caller: Python takes any.
fn rule_fits(rule: &serde_json::Value) -> bool {
    use serde_json::Value;
    let words = |value: &Value| value.as_str().is_some_and(|word| !word.is_empty());
    rule.get("triage").is_none_or(Value::is_string)
        && ["personal", "evidence"]
            .iter()
            .all(|key| rule.get(key).is_none_or(Value::is_boolean))
        && rule["when"].as_object().is_none_or(|when| {
            when.iter().all(|(key, value)| match value {
                Value::Array(list) => !list.is_empty() && list.iter().all(words),
                Value::Bool(_) => matches!(key.as_str(), "to_me" | "team"),
                other => words(other),
            })
        })
}

/// Ok for a file that holds one plain YAML document. Python takes the last of
/// two equal keys, so a repeated key can change what it reads.
fn plain_yaml(store: &Store, path: &Path) -> Option<()> {
    let text = String::from_utf8(store.read_bytes(path, false).ok()??).ok()?;
    let value = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    careerbrew_vault::json_yaml::plain_document(&text, &value).then_some(())
}

/// PyYAML's value of a file, when JSON holds it with the same types. None for
/// text PyYAML raises on or may read otherwise, and for a date, a number
/// that is not finite or a key that is not text.
fn pyyaml_value(store: &Store, path: &Path) -> Option<serde_json::Value> {
    let text = String::from_utf8(store.read_bytes(path, false).ok()??).ok()?;
    // Only rules are read. Extra metadata may contain dates or large integers.
    let value = careerbrew_vault::pyyaml_read::read(&text).ok()?;
    let Canon::Map(pairs) = &value else {
        return Some(careerbrew_setup::value::from_canon(&value));
    };
    let rules = pairs
        .iter()
        .find(|(k, _)| matches!(k,Canon::Str(name) if name=="rules"));
    Some(match rules {
        Some((_, v)) => serde_json::json!({"rules":careerbrew_setup::value::from_canon(v)}),
        None => serde_json::json!({}),
    })
}

/// The owner's feed rules as `signals.feed_rule_proposals` reads them. The
/// inner None is Python's `FeedError`: no rule is proposed, and the inbox
/// still works. The outer None hands over YAML that Rust may read in another
/// way, or that stops Python.
///
/// YAML that the store reader refuses (a merge key, a repeated key) is read
/// with the PyYAML reader.
fn inbox_feed_rules(store: &Store, root: &Path) -> Option<Option<Vec<serde_json::Value>>> {
    const RULES: &str = "work/feed-rules.yaml";
    let path = root.join(RULES);
    if absent(&path) {
        return Some(Some(Vec::new()));
    }
    let data = match plain_yaml(store, &path) {
        Some(()) => load(store, root, RULES).ok()?,
        None => Some(pyyaml_value(store, &path)?),
    };
    let Some(data) = data.filter(filled) else {
        return Some(Some(Vec::new()));
    };
    let Some(map) = data.as_object() else {
        return Some(None);
    };
    let Some(list) = map.get("rules") else {
        return Some(Some(Vec::new()));
    };
    let Some(mut list) = list.as_array().cloned() else {
        return Some(None);
    };
    if !list.iter().all(rule_fits) {
        return Some(None);
    }
    // Python takes any name, and reads a false `when` as no condition.
    for rule in list.iter_mut().filter_map(serde_json::Value::as_object_mut) {
        rule.remove("name");
        if rule.get("when").is_some_and(|when| !filled(when)) {
            rule.remove("when");
        }
    }
    let count = list.len();
    Some(
        careerbrew_feed::feed::rules_from(&list)
            .ok()
            .map(|mut rules| {
                // The built-in rules follow the owner's.
                rules.truncate(count);
                rules
            }),
    )
}

/// None when Python would stop on the owner's feed rules or live sources.
/// The native readers take more forms, so those go to Python.
fn python_takes_feed_settings(store: &Store, root: &Path) -> Option<()> {
    use serde_json::Value;
    let rules = "work/feed-rules.yaml";
    let path = root.join(rules);
    if !absent(&path) {
        plain_yaml(store, &path)?;
    }
    if let Some(value) = load(store, root, rules).ok()? {
        if let Some(list) = value.get("rules") {
            let named = |rule: &Value| {
                rule.get("name")
                    .is_none_or(|name| name.is_string() || name.is_null())
            };
            if !list
                .as_array()?
                .iter()
                .all(|rule| named(rule) && rule_fits(rule))
            {
                return None;
            }
        }
    }
    careerbrew_feed::feed::rules(root).ok()?;
    let sources = "work/live-sources.yaml";
    if let Some(value) = load(store, root, sources).ok()? {
        let rows = value.get("sources").and_then(Value::as_array);
        let typed = rows.into_iter().flatten().all(|source| {
            source["name"].is_string()
                && source
                    .get("inbox")
                    .is_none_or(|inbox| inbox.is_string() || inbox.is_null())
        });
        if !typed {
            return None;
        }
        careerbrew_live::live::read_sources(&value, sources).ok()?;
    }
    Some(())
}

/// The files `transcript.store` reads or locks, checked before the first
/// write. `name` is the transcript as the person gave it.
fn transcript_stop(
    store: &Store,
    root: &Path,
    session: &Path,
    name: &str,
    since: &str,
) -> Result<(), Stop> {
    // `_locked` opens the lock to append.
    let lock = root.join("work/feed/.lock");
    if !absent(&lock) {
        std::fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(&lock)
            .map_err(|_| Stop::HandOver)?;
    }
    let bytes = std::fs::read(session).map_err(|_| Stop::HandOver)?;
    let text = String::from_utf8_lossy(&bytes);
    use careerbrew_feed::transcript;
    let invalid = |line: usize, key: &str| {
        Stop::Repair(careerbrew_vault::damaged::message(
            input_name(root, name),
            &format!("line {line}"),
            &format!("key {key} contains an unreadable tool reply"),
            "restore it from a backup",
        ))
    };
    let mut cut = std::collections::HashSet::new();
    for (number, line) in text.split('\n').enumerate() {
        for piece in python_lines(line) {
            if matches!(transcript::mend(piece), std::borrow::Cow::Owned(_)) {
                cut.insert(number + 1);
            }
            // A Codex line is written again as JSON text and may be stored:
            // non-finite values cannot be saved as JSON.
            if matches!(transcript::mend_numbers(piece), std::borrow::Cow::Owned(_))
                && super::rust12::python_value(piece)
                    .is_some_and(|row| row["type"] == "response_item" || row["type"] == "event_msg")
            {
                return Err(invalid(number + 1, "payload"));
            }
            match line_reads(piece) {
                Some(true) => {}
                Some(false) => {
                    let problem = format!("line {} holds a value the app cannot read", number + 1);
                    return damaged(name, problem);
                }
                None => return Err(Stop::HandOver),
            }
        }
    }
    let pairs = transcript::tool_map(root).map_err(|_| Stop::HandOver)?;
    let odd = transcript::unhashable_reply(session, &pairs, since).map_err(|_| Stop::HandOver)?;
    if let Some(line) = odd {
        return Err(invalid(line, "type"));
    }
    let replies = transcript::reply_texts(session, &pairs).map_err(|_| Stop::HandOver)?;
    for (line, reply) in replies {
        if (cut.contains(&line) && reply.contains('\u{fffd}')) || !reply_reads(&reply) {
            return Err(invalid(line, "content"));
        }
    }
    // Python saves another value for some types, so it saves the event.
    if !transcript::plain_types(session, &pairs).map_err(|_| Stop::HandOver)? {
        return Err(Stop::HandOver);
    }
    // Python reads the roster and `feed_keep_days` only in `feed.ingest`.
    if transcript::calls_ingest(session, &pairs, since).map_err(|_| Stop::HandOver)? {
        team_stop(store, root)?;
        let settings = load(store, root, "settings.yaml")?.unwrap_or_default();
        if careerbrew_feed::feed::keep_cut(&settings).is_none() {
            let problem = if careerbrew_feed::feed::keep_days(&settings).is_none() {
                "key feed_keep_days is not a whole number of days"
            } else {
                "key feed_keep_days reaches outside the years 1 to 9999"
            };
            return damaged("settings.yaml", problem);
        }
    }
    Ok(())
}

/// False for a text `str.splitlines` splits at more places than `lines`.
pub(super) fn python_splits_alike(text: &str) -> bool {
    !text.chars().any(|c| {
        matches!(
            c,
            '\r' | '\u{0b}' | '\u{0c}' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    })
}

/// A list or a map cannot be tested for membership of a Python set.
fn unhashable(value: &serde_json::Value) -> bool {
    value.is_array() || value.is_object()
}

/// No number past `f64` or `time_t`, which `_at` cannot turn into a time.
fn small(value: &serde_json::Value) -> bool {
    !value.is_number() || value.as_f64().is_some_and(|n| n.abs() < 9.2e18)
}

/// One transcript line: Some(false) when `transcript.store` stops on it, None
/// when Python may read it and this app cannot. Only the fields `_normalized`
/// reads are looked at; `unhashable_reply` reads the blocks of a reply.
fn line_reads(text: &str) -> Option<bool> {
    use serde_json::Value;
    let Some(row) = super::rust12::python_value(text) else {
        return matches!(python_json(text), PyJson::Rejects).then_some(true);
    };
    // `row.get("type") in {...}`, unless `message` is a map.
    if row.is_object() && !row["message"].is_object() && unhashable(&row["type"]) {
        return Some(false);
    }
    let payload: &Value = &row["payload"];
    if row["type"] == "event_msg" && payload["type"] == "mcp_tool_call_end" {
        // `(value or {}).get(...)`.
        let result = &payload["result"];
        let parts = [&payload["invocation"], result, &result["Ok"]];
        if parts.iter().any(|part| filled(part) && !part.is_object()) {
            return Some(false);
        }
    }
    Some(true)
}

/// `transcript._parse` and `_unwrap` of a reply or a saved-output file: true
/// when this app reads it as Python does. A list of text blocks holds another
/// such text.
fn reply_reads(text: &str) -> bool {
    use serde_json::Value;
    fn plain(value: &Value) -> bool {
        match value {
            Value::Object(map) => map.values().all(plain),
            Value::Array(items) => items
                .iter()
                .all(|item| !unhashable(&item["type"]) && plain(item)),
            _ => small(value),
        }
    }
    let text = text.replace("\r\n", "\n");
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return matches!(python_json(&text), PyJson::Rejects)
            && python_lines(&text).all(|line| match serde_json::from_str::<Value>(line) {
                Ok(value) => plain(&value),
                Err(_) => matches!(python_json(line), PyJson::Rejects),
            });
    };
    let blocks = value.as_array().filter(|blocks| {
        !blocks.is_empty()
            && blocks
                .iter()
                .all(|block| matches!(block["type"].as_str(), Some("text" | "input_text")))
    });
    plain(&value)
        && blocks.is_none_or(|blocks| {
            let joined: Vec<&str> = blocks
                .iter()
                .map(|block| block["text"].as_str().unwrap_or_default())
                .collect();
            reply_reads(&joined.join("\n"))
        })
}

fn feed_transcript(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use super::rust09::populated::{memory, ready, Ingest};
    use careerbrew_feed::transcript;

    let file = args.text("file")?;
    let root = &ctx.root;
    let context = vault_context()?;
    let store = context.store();
    let fix = "correct it, or restore it from a good backup";
    let tools = match tool_sources(&store, root) {
        Ok(tools) => tools,
        Err(stop) => return say_stop(ctx, "work.feed", stop, fix),
    };
    if tools == 0 {
        make_dirs(root, &[])?;
        return cli_error(ctx, "work.feed", "feederror", NO_TOOL_MAP);
    }
    let path = feed_file(file)?;
    if !path.is_file() {
        make_dirs(root, &[])?;
        return cli_error(ctx, "work.feed", "feederror", NO_TRANSCRIPT);
    }
    // Python reports a bad `--since` before it reads a line.
    let since = match transcript::since_cut(args.text("since").unwrap_or("")) {
        Ok(since) => since,
        Err(error) => {
            make_dirs(root, &[])?;
            let class = error.class.to_ascii_lowercase();
            return cli_error(ctx, "work.feed", &class, &error.message);
        }
    };
    let sync = "work/memory-sync.json";
    if !absent(&root.join(sync))
        && !matches!(
            store.read_json(&root.join(sync), Canon::Map(vec![]), false),
            Ok(Canon::Map(_))
        )
    {
        let (text, sealed) = super::rust12::file_text(&store, root, sync)
            .ok()
            .flatten()
            .unwrap_or_default();
        let place = if !sealed && text.lines().count() > 1 {
            let line = serde_json::from_str::<serde_json::Value>(&text)
                .err()
                .map_or(1, |e| e.line());
            format!("line {line}")
        } else {
            "item 1".to_owned()
        };
        let msg = careerbrew_vault::damaged::message(
            sync,
            &place,
            "memory-sync needs a JSON object",
            "restore it from a backup",
        );
        return say_stop(ctx, "work.feed", Stop::Repair(msg), fix);
    }
    if let Err(stop) = transcript_stop(&store, root, &path, file, &since) {
        return say_stop(ctx, "work.feed", stop, fix);
    }

    let Some(allowed) = ready(ctx) else {
        let stop = saved_stop(&store, root).err()?;
        if let Stop::Damaged(file, problem) = &stop {
            if !transcript::keeps_an_item(&path, &transcript::tool_map(root).ok()?, &since).ok()? {
                let place = problem
                    .strip_prefix("line ")
                    .and_then(|p| p.split_whitespace().next())
                    .map_or_else(|| "item 1".to_owned(), |n| format!("line {n}"));
                let msg = careerbrew_vault::damaged::message(
                    file,
                    &place,
                    "feed record needs an object",
                    "restore it from a backup",
                );
                return say_stop(ctx, "work.feed", Stop::Repair(msg), fix);
            }
        }
        return say_stop(ctx, "work.feed", stop, fix);
    };
    python_takes_feed_settings(&store, root)?;
    let sources = transcript::mapped_sources(&transcript::tool_map(root).ok()?);
    let result =
        match transcript::store(root, &path, args.text("since").unwrap_or(""), &Ingest(root)) {
            Ok(result) => result,
            Err(error) => {
                return cli_error(
                    ctx,
                    "work.feed",
                    &error.class.to_ascii_lowercase(),
                    &error.message,
                )
            }
        };
    let (code, mut stdout) = careerbrew_feed::cli::transcript_output(&result, &sources);
    if (result["new"].as_u64().unwrap_or_default() > 0
        || result["updated"].as_u64().unwrap_or_default() > 0)
        && !memory(ctx, allowed, &mut stdout)
    {
        return cli_error(
            ctx,
            "work.feed",
            "oserror",
            "could not update project memory",
        );
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `work feed cycle` when `feed.mark_cycle` finds no required source: no
/// tool map, no required owner or plugin source, and a `--require` with no
/// name in it.
fn feed_cycle(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = &ctx.root;
    let declared = careerbrew_live::health::declared(root).ok()?;
    let explicit_requirement = args
        .text("require")
        .is_some_and(|value| value.split(',').any(|part| !part.trim().is_empty()));
    if explicit_requirement
        || !absent(&careerbrew_feed::feed::cycle_path(root))
        || !declared.1.is_empty()
    {
        return cycle::run(args, ctx, terms);
    }
    if tool_source_count(root)? != 0 {
        return None;
    }
    make_dirs(root, &[])?;
    cli_error(ctx, "work.feed", "feederror", NO_REQUIRED)
}

/// The first character of a text `json.loads` can read as a value (after
/// its own whitespace): a string, an object, an array, `null`, `true`,
/// `false`, `NaN`, `Infinity`, or a number.
fn json_start(c: char) -> bool {
    matches!(c, '"' | '{' | '[' | 'n' | 't' | 'f' | 'N' | 'I' | '-') || c.is_ascii_digit()
}

/// Validate all lines before ingest.
fn feed_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let file = args.text("file")?;
    let text = if file == "-" {
        super::stdin_text()?
    } else {
        let path = feed_file(file)?;
        match path.metadata() {
            Ok(meta) if meta.is_file() => std::fs::read_to_string(path).ok()?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = careerbrew_policy::approvals::py_repr(path.to_str()?);
                return cli_error(
                    ctx,
                    "work.feed",
                    "filenotfounderror",
                    &format!("[Errno 2] No such file or directory: {name}"),
                );
            }
            _ => return None,
        }
    };
    let plugin = args.text("plugin").unwrap_or("");
    let source = args.text("source").unwrap_or("");
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // `str.splitlines` also splits
    // on these; `str.strip` and `str.trim` differ on \x1c to \x1f.
    if text.chars().any(|c| {
        matches!(
            c,
            '\u{0b}' | '\u{0c}' | '\u{1c}'..='\u{1f}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }) {
        return None;
    }
    let mut verdict = None;
    for (n, line) in text.split('\n').enumerate() {
        if line.trim().is_empty() {
            // Blank to `str.strip`; JSON whitespace too only when it is
            // spaces and tabs.
            if line.chars().any(|c| c != ' ' && c != '\t') {
                return None;
            }
            continue;
        }
        let first = line.trim_start_matches([' ', '\t']).chars().next()?;
        if json_start(first) {
            return ingest_file(ctx, &text, plugin, source, file);
        }
        verdict = Some(n + 1);
        break;
    }
    if !plugin.is_empty() || !source.is_empty() {
        return None;
    }
    let message = match verdict {
        Some(n) => format!("line {n}: not JSON {LINE_FIX}"),
        None => format!("no events in the input {LINE_FIX}"),
    };
    make_dirs(&ctx.root, &[])?;
    cli_error(ctx, "work.feed", "feederror", &message)
}

/// Convert only the analysis fields. Python keeps the original JSON types
/// and uses insertion order when it prints a mapping inside a field.
fn feed_strings(row: &mut serde_json::Value, line: &str) -> Option<bool> {
    use serde_json::Value;
    const FIELDS: &[&str] = &[
        "id",
        "at",
        "title",
        "kind",
        "actor",
        "actor_id",
        "source",
        "text",
        "url",
        "thread",
        "channel",
        "from",
        "status",
        "importance",
    ];
    if !FIELDS.iter().any(|key| {
        row.get(*key)
            .is_some_and(|v| !v.is_string() && !v.is_null())
    }) {
        return Some(false);
    }
    let Canon::Map(pairs) = careerbrew_vault::json_yaml::json_read(line).ok()? else {
        return None;
    };
    let original = row.get("original").is_none().then(|| row.clone());
    for key in FIELDS {
        let Some(value) = map_get(&pairs, key).ok()? else {
            continue;
        };
        if !matches!(value, Canon::Str(_)) {
            row[*key] = Value::String(if truthy(value) {
                super::rust19levels::py_str(value)
            } else {
                String::new()
            });
        }
    }
    if let Some(original) = original {
        row["original"] = original;
    }
    Some(true)
}

fn input_name<'a>(root: &Path, file: &'a str) -> &'a str {
    let path = Path::new(file);
    path.strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .or_else(|| path.file_name()?.to_str())
        .unwrap_or("input")
}

fn ingest_file(ctx: &Ctx, text: &str, plugin: &str, source: &str, file: &str) -> Option<Outcome> {
    use super::rust09::populated::{memory, memory_stop, ready_for_add, Ingest};
    use careerbrew_feed::feed;
    use serde_json::Value;
    if !plugin.is_empty()
        && (!ctx.plugins_present()
            || !careerbrew_setup::redaction::installed()?
                .iter()
                .any(|p| p.name == plugin))
    {
        // Python records a failed source before it refuses the plugin.
        if !source.is_empty() {
            return None;
        }
        let message = format!("plugin {plugin} is not installed (see `careerbrew plugin list`)");
        return cli_error(ctx, "work.feed", "feederror", &message);
    }
    let (terms, _) = ctx.scan_terms()?;
    let raw = match serde_json::from_str::<Value>(text) {
        Ok(value) => match feed::raw_events(&value, source) {
            Ok(events) => events.is_some(),
            Err(error) => return cli_error(ctx, "work.feed", "feederror", &error.message),
        },
        // Only split a rejected document into lines. Python can read a
        // multiline reply with values that serde_json cannot represent.
        Err(_) => match python_json(text) {
            PyJson::Rejects => false,
            PyJson::Reads | PyJson::Unknown => return None,
        },
    };
    let mut prepared = Vec::new();
    for (index, line) in text
        .lines()
        .enumerate()
        .filter(|(_, line)| !raw && !line.trim().is_empty())
    {
        let refuse = |wrong: &str, fix: &str| {
            let message = careerbrew_vault::damaged::message(
                input_name(&ctx.root, file),
                &format!("line {}", index + 1),
                wrong,
                fix,
            );
            say_stop(ctx, "work.feed", Stop::Repair(message), "")
        };
        let mut row: Value = match serde_json::from_str(line) {
            Ok(row) => row,
            // A parser limit or a value only Python can read is not damage.
            Err(_)
                if (!prepared.is_empty() || line.trim_start().starts_with('{'))
                    && matches!(python_json(line), PyJson::Rejects) =>
            {
                return refuse(
                    "invalid JSON",
                    "write one JSON object per line with id, at and title",
                );
            }
            Err(_) => return None,
        };
        let lacks = ["id", "at", "title"].iter().any(|key| {
            !careerbrew_feed::truthy(row.get(key))
                || row[key].as_str().is_some_and(|s| s.trim().is_empty())
        });
        if lacks {
            // Python names the missing fields, and no private value.
            let error =
                feed::clean_with_terms(&row, &format!("line {}", index + 1), &terms).err()?;
            feed::note_failure(&ctx.root, source).ok()?;
            return cli_error(ctx, "work.feed", "feederror", &error.message);
        }
        let implicit_original = row.get("original").is_none();
        let changed = feed_strings(&mut row, line)?;
        if row
            .get("source")
            .and_then(Value::as_str)
            .is_some_and(|v| !v.is_empty() && feed::source_name(v).is_err())
        {
            return refuse("key source is invalid", "use a short lowercase name");
        }
        let cleaned = match feed::clean_with_terms(&row, "event", &terms) {
            Ok(cleaned) => cleaned,
            Err(error) if error.message.contains("actor must be") => {
                return refuse("key actor is invalid", "write me, other or bot")
            }
            Err(error) if error.message.contains("tags is a list") => {
                return refuse("key tags is invalid", "write a list of words")
            }
            Err(_) => {
                return refuse(
                    "key at is not an ISO time",
                    "write at as 2026-10-21T14:03:00Z",
                )
            }
        };
        if changed {
            // A plugin namespaces the ID before taking the original.
            if implicit_original
                && !plugin.is_empty()
                && !cleaned["id"].as_str()?.starts_with(&format!("{plugin}:"))
            {
                let id = careerbrew_feed::feed::whole_id(&row["id"]);
                row["original"]["id"] = Value::String(format!("{plugin}:{id}"));
            }
            prepared.push(std::borrow::Cow::Owned(serde_json::to_string(&row).ok()?));
        } else {
            prepared.push(std::borrow::Cow::Borrowed(line));
        }
    }
    let normalized;
    let text = if prepared
        .iter()
        .any(|line| matches!(line, std::borrow::Cow::Owned(_)))
    {
        normalized = prepared.join("\n");
        &normalized
    } else {
        text
    };
    // The storage reader accepts duplicate anchors. Validate the saved text
    // independently before it can admit an import. Leave I/O to ready_for_add.
    let projects = "work/projects.yaml";
    let mut location = String::new();
    if let Ok(Some((saved, sealed))) =
        super::rust12::file_text(&vault_context()?.store(), &ctx.root, projects)
    {
        use careerbrew_vault::pyyaml_read::{read, NoValue};
        match read(&saved) {
            Ok(_) => {
                if !sealed {
                    if let Some(index) = saved.lines().position(|line| {
                        let line = line.trim();
                        !line.is_empty() && !line.starts_with('#') && line != "---"
                    }) {
                        location = format!(", line {}", index + 1);
                    }
                }
            }
            Err(NoValue::Refused(_)) => return None,
            Err(NoValue::Error) => {
                let place = if sealed {
                    "item 1, key projects".to_owned()
                } else {
                    let line = careerbrew_vault::json_yaml::yaml_error_line(&saved)
                        .or_else(|| {
                            careerbrew_vault::damaged::line_of(&saved, "yaml", &["projects"])
                        })
                        .unwrap_or(1)
                        .min(saved.lines().count().max(1));
                    format!("line {line}")
                };
                let message = careerbrew_vault::damaged::message(
                    projects,
                    &place,
                    "key projects is not readable YAML",
                    "restore it from a backup",
                );
                return say_stop(ctx, "work.feed", Stop::Repair(message), "");
            }
        }
    }
    let import = match ready_for_add(ctx, &location)? {
        Ok(import) => import,
        Err(stopped) => return Some(stopped),
    };
    let result = match feed::add_lines_with_terms(
        &ctx.root,
        text,
        plugin,
        source,
        &Ingest(&ctx.root),
        &terms,
    ) {
        Ok(stats) => stats,
        Err(e) => return cli_error(ctx, "work.feed", &e.class.to_ascii_lowercase(), &e.message),
    };
    let skipped = match result["skipped"].as_u64().unwrap_or_default() {
        0 => String::new(),
        count => format!(", {count} skipped (no id, time, or title)"),
    };
    let mut stdout = format!("added {} event(s), updated {}{skipped}; originals kept encrypted, apart from the analysis (see: careerbrew work feed show)\n",result["new"],result["updated"]);
    let allowed = import.allowed;
    if let Some((class, message)) = import.publication_error {
        if import.forget_personal {
            memory_stop(ctx);
        }
        let mut stopped = cli_error(ctx, "work.feed", class, "")?;
        stopped.stdout = stdout;
        let repair =
            format!("error: {message}. Events were saved. Project memory was not updated.\n");
        stopped.stderr = careerbrew_policy::outputs::redact_union(&repair, &terms);
        stopped.code = 1;
        return Some(stopped);
    }
    if !memory(ctx, allowed, &mut stdout) {
        return cli_error(
            ctx,
            "work.feed",
            "oserror",
            "could not update project memory",
        );
    }
    done(stdout)
}

// ---------- wave 8: day inbox ----------

use careerbrew_day::inbox::{self, cstr, ctext, set_key, Pairs, EXPIRED_SHOWN};

/// `inbox.load()` for this module and `rust29f_refresh`; None refuses.
pub(super) fn inbox_items(store: &Store, path: &Path) -> Option<inbox::InboxFile> {
    // Every caller passes `<root>/day/inbox.json`.
    inbox::load(store, path.parent()?.parent()?).ok()
}

const DEFAULT_QUESTIONS_PER_DAY: usize = 5;
const NOT_A_COUNT: &str = "questions_per_day in settings.yaml is not a whole number, so run careerbrew config set questions_per_day 5.";

/// Python's `int(value)` as a number of open questions: text, a decimal
/// number or a boolean too, and 0 for a negative one. None where `int` raises.
fn python_count(value: &serde_json::Value) -> Option<usize> {
    use careerbrew_policy::text::{is_decimal, is_space};
    match value {
        serde_json::Value::Bool(flag) => Some(usize::from(*flag)),
        // `as` cuts a fraction, and a negative number gives 0.
        serde_json::Value::Number(n) => n
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .or_else(|| n.as_f64().map(|f| f as usize)),
        serde_json::Value::String(text) => {
            let text = text.trim_matches(is_space);
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            let mut count = 0usize;
            let mut length = 0;
            // One `_` may stand between two digits.
            for group in digits.split('_') {
                if group.is_empty() {
                    return None;
                }
                for c in group.chars() {
                    if !is_decimal(c) {
                        return None;
                    }
                    // Each script's digits are a run of ten that starts at 0.
                    let before = (1..50)
                        .take_while(|k| char::from_u32(c as u32 - k).is_some_and(is_decimal))
                        .count();
                    count = count.saturating_mul(10).saturating_add(before % 10);
                    length += 1;
                }
            }
            // Python refuses more than 4300 digits.
            (length <= 4300).then_some(if text.starts_with('-') { 0 } else { count })
        }
        _ => None,
    }
}

/// The first Jira source of `work/sources.yaml`, then of
/// `work/connectors.yaml`, which `evidence.sources_list` gives before any
/// plugin source. A row of another kind gives the inbox only links, which
/// `inbox::open_view` reads. None refuses a shape Python may read.
fn home_jira(store: &Store<'_>, root: &Path) -> Option<Option<Canon>> {
    let mut jira = None;
    for (file, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let data = store.read_yaml(&root.join(file), Canon::Null, false).ok()?;
        if !careerbrew_day::inbox::truthy(&data) {
            continue;
        }
        if !matches!(data, Canon::Map(_)) {
            return None;
        }
        match super::rust14::get(&data, key) {
            None => {}
            Some(Canon::Map(rows)) if rows.is_empty() => {}
            Some(Canon::List(rows)) => {
                for row in rows {
                    if cstr(row, "kind")? == "jira" && jira.is_none() {
                        jira = Some(row.clone());
                    }
                }
            }
            Some(_) => return None,
        }
    }
    Some(jira)
}

/// The saved notifications, for `signals.feed_rule_proposals`. None refuses a
/// shape Python may read in another way.
fn notices(store: &Store<'_>, root: &Path) -> Option<Vec<Value>> {
    let data = store
        .read_json(&root.join("day/notifications.json"), Canon::Null, false)
        .ok()?;
    if data == Canon::Null {
        return Some(Vec::new());
    }
    let Canon::List(items) = super::rust14::get(&data, "items")? else {
        return None;
    };
    items
        .iter()
        .all(|item| {
            matches!(item, Canon::Map(_))
                && (cstr(item, "status") != Some("dismissed") || cstr(item, "key").is_some())
        })
        .then(|| {
            items
                .iter()
                .map(careerbrew_setup::value::from_canon)
                .collect()
        })
}

/// One saved project as `inbox.candidates` reads it, archived or not.
fn readable_project(project: &Canon) -> Option<()> {
    use super::rust14::get;
    use careerbrew_day::inbox::truthy;
    let text = |key| matches!(get(project, key), None | Some(Canon::Null | Canon::Str(_)));
    let Some(Canon::List(sources)) = get(project, "sources") else {
        return None;
    };
    if !sources.iter().all(|source| cstr(source, "ref").is_some())
        || !text("parent")
        || !text("memory")
        || !matches!(get(project, "tasks"), None | Some(Canon::List(_)))
        // `.nan` is true in Python and is lost in the JSON value.
        || matches!(get(project, "archived_at"), Some(Canon::Float(_)))
    {
        return None;
    }
    let listed = matches!(get(project, "proposed"), None | Some(Canon::List(_)));
    (listed || get(project, "archived_at").is_some_and(truthy)).then_some(())
}

/// The names in `work/projects.yaml`, in file order, when every project has
/// a shape Python reads.
pub(super) fn project_names(store: &Store<'_>, root: &Path) -> Option<Vec<String>> {
    use careerbrew_day::inbox::truthy;
    let saved = store
        .read_yaml(&root.join("work/projects.yaml"), Canon::Null, false)
        .ok()?;
    if !truthy(&saved) {
        return Some(Vec::new());
    }
    if !matches!(saved, Canon::Map(_)) {
        return None;
    }
    match super::rust14::get(&saved, "projects") {
        None => Some(Vec::new()),
        Some(empty) if !truthy(empty) => Some(Vec::new()),
        Some(Canon::Map(projects)) => projects
            .iter()
            .map(|(name, project)| match name {
                Canon::Str(name) => readable_project(project).map(|()| name.clone()),
                _ => None,
            })
            .collect(),
        Some(_) => None,
    }
}

/// Check the project priority and evidence before any writes. GitHub
/// evidence can also carry tags as text or a map.
fn readable_work(store: &Store<'_>, root: &Path) -> Option<()> {
    let settings = store
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    if super::rust14::get(&settings, "project_priority").is_some_and(|value| {
        careerbrew_day::inbox::truthy(value)
            && !matches!(value, Canon::Str(_) | Canon::List(_) | Canon::Map(_))
    }) {
        return None;
    }
    let rows = store
        .read_jsonl(&root.join("work/evidence.jsonl"), false)
        .ok()?;
    rows.iter()
        .map(careerbrew_setup::value::from_canon)
        .all(|row| {
            row.as_object().is_some_and(|row| {
                row.get("title").is_none_or(Value::is_string)
                    && row.get("at").is_none_or(|at| {
                        at.as_str().is_some_and(|at| {
                            careerbrew_vault::clock::aware_at(&at.replace('Z', "+00:00")).is_some()
                        })
                    })
                    && row.get("tags").is_none_or(|tags| {
                        tags.as_array()
                            .is_some_and(|tags| tags.iter().all(Value::is_string))
                            || (row.get("kind").and_then(Value::as_str) == Some("github")
                                && (tags.is_string() || tags.is_object()))
                    })
            })
        })
        .then_some(())
}

/// `projects.root`: the top of a parent chain, or the first name of a loop.
fn project_root<'a>(every: &'a serde_json::Map<String, Value>, name: &'a str) -> &'a str {
    let parent = |name: &str| every.get(name).and_then(|p| p["parent"].as_str());
    let mut chain = vec![name];
    let mut current = parent(name).unwrap_or("");
    while every.contains_key(current) && !chain.contains(&current) {
        chain.push(current);
        current = parent(current).unwrap_or("");
    }
    match chain.iter().position(|step| *step == current) {
        Some(at) => chain[at..].iter().copied().min().unwrap_or(name),
        None => chain.last().copied().unwrap_or(name),
    }
}

type ProjectSources = (
    Vec<(String, Pairs)>,
    std::collections::BTreeSet<String>,
    bool,
);

/// The proposed sources of each project, in file order, the refs of every
/// project source, and whether a project is saved.
pub(super) fn project_sources(
    store: &Store<'_>,
    root: &Path,
    terms: &[String],
) -> Option<ProjectSources> {
    let names = project_names(store, root)?;
    let mut proposed = Vec::new();
    let mut refs = std::collections::BTreeSet::new();
    if names.is_empty() {
        return Some((proposed, refs, false));
    }
    let every = careerbrew_projects::projects::load(root).ok()?;
    for name in &names {
        let project = every.get(name)?;
        for source in project["sources"].as_array()? {
            refs.insert(source["ref"].as_str()?.to_owned());
        }
        if careerbrew_day::truthy(project.get("archived_at")) {
            continue;
        }
        for found in project["proposed"].as_array().into_iter().flatten() {
            proposed.push(inbox::candidates::source_item(name, found, terms).ok()?);
        }
    }
    Some((proposed, refs, true))
}

/// The notes question of each project tree with no memory file. None refuses
/// a shape Python stops on.
pub(super) fn memory_questions(store: &Store<'_>, root: &Path) -> Option<Vec<(String, Pairs)>> {
    // Python asks in file order, which the loaded value does not keep.
    let names = project_names(store, root)?;
    if names.is_empty() {
        return Some(Vec::new());
    }
    let value = careerbrew_projects::projects::load(root).ok()?;
    let every = value.as_object()?;
    let mut waiting = Vec::new();
    for name in &names {
        let project = every.get(name)?.as_object()?;
        if careerbrew_day::truthy(project.get("archived_at")) {
            continue;
        }
        if project.get("kind").and_then(Value::as_str) != Some("promise")
            && careerbrew_projects::projects::notes_path(&value, name).is_empty()
        {
            waiting.push(name.as_str());
        }
    }
    let mut questions = Vec::new();
    for name in &waiting {
        if project_root(every, name) != *name {
            continue;
        }
        let under = waiting
            .iter()
            .filter(|other| *other != name && project_root(every, other) == *name)
            .count();
        let tail = match under {
            0 => String::new(),
            1 => " and the 1 project under it".to_owned(),
            n => format!(" and the {n} projects under it"),
        };
        let id = watch::item_id("memory", name)?;
        let text = format!("Where should notes for project {name}{tail} go? (a file path)");
        let data = Canon::Map(vec![(ctext("project"), ctext(*name))]);
        let item = watch::item(id.clone(), ("question", "memory"), text, None, data);
        questions.push((id, item));
    }
    Some(questions)
}

/// One gap: its id, name and coverage.
pub(super) type Gap = (String, String, f64);

/// A refresh reads its promotion settings and leaves unrelated keys alone.
pub(super) fn top_gap_with(ctx: &Ctx, at: &careerbrew_career::when::At) -> Option<Option<Gap>> {
    top_gap(ctx, at, None)
}

/// The top promotion gap as `inbox.candidates` reads it:
/// `promo.gaps(promo.assess(ladder, level))[0]`, or Some(None) with no
/// gap. None refuses: a setting, a ladder or a value Python could read
/// another way, or a `LadderError`.
fn top_gap(
    ctx: &Ctx,
    at: &careerbrew_career::when::At,
    evidence: Option<&[Value]>,
) -> Option<Option<Gap>> {
    use careerbrew_career::promo;
    let settings = super::rust18::read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let team = ctx.team_layers()?;
    let setting = |key: &str, default: &str| -> Option<String> {
        match settings.get(key) {
            None => match team.get(key) {
                Some((Canon::Str(value), _)) => Some(value.clone()),
                Some(_) => None,
                None => Some(default.to_owned()),
            },
            Some(value) => value.as_str().map(str::to_owned),
        }
    };
    let ladder = setting("ladder", "generic-swe")?;
    let level = setting("target_level", "senior")?;
    let lads = promo::ladders().ok()?;
    // inbox.candidates catches LadderError and makes no goal proposal.
    let Some(lad) = lads.get(&ladder) else {
        return Some(None);
    };
    let levels: Vec<&str> = lad
        .get("levels")?
        .as_array()?
        .iter()
        .map(|v| v.as_str())
        .collect::<Option<_>>()?;
    if !levels.contains(&level.as_str()) {
        return Some(None);
    }
    if lad
        .get("window_months")
        .is_some_and(|value| !(value.is_i64() || value.is_u64()))
    {
        return None;
    }
    for comp in lad.get("competencies")?.as_array()? {
        comp.get("id")?.as_str()?;
        comp.get("name")?.as_str()?;
        if !comp.get("weight")?.is_number() {
            return None;
        }
        if comp.get("effort").is_some_and(|v| !v.is_number()) {
            return None;
        }
        if !comp.get("expect")?.get(&level)?.is_number() {
            return None;
        }
        if comp.get("how_to_close").is_some_and(|v| !v.is_string()) {
            return None;
        }
    }
    // Rows read by the caller are assessed as given: `evidence::path` would
    // create work/ before we know we can save. A long-term goal still ranks
    // the gaps.
    let assessment = match evidence {
        Some(rows) => {
            let words = promo::long_term_words().ok()?;
            promo::assess_inputs(&ladder, &level, at, lad, rows, &words)
        }
        None => promo::assess(&ladder, &level, at).ok()?,
    };
    let gaps = promo::gaps(&assessment);
    if gaps
        .iter()
        .any(|g| !g.priority.is_finite() || !g.coverage.is_finite())
    {
        return None;
    }
    Some(
        gaps.first()
            .map(|g| (g.id.clone(), g.name.clone(), g.coverage)),
    )
}

/// The fresh goal proposal: id, text, why and data.
pub(super) type Goal = (String, String, String, Canon);

pub(super) fn goal_item(gap: Gap, when: String) -> Option<Goal> {
    let (gid, name, coverage) = gap;
    let digest = careerbrew_vault::helpers::digest(&[ctext("goal"), Canon::Str(gid)]).ok()?;
    let id = format!("goal-{}", digest.get(..8)?);
    let pct = careerbrew_career::py::percent(coverage);
    let text =
        format!("New goal: close the {name} gap by {when} (top promotion gap, {pct} covered)");
    let why = format!(
        "{name} is your top promotion gap: your evidence covers {pct} of it, and you have no upcoming goal"
    );
    let data = Canon::Map(vec![
        (ctext("kind"), ctext("promotion")),
        (ctext("title"), Canon::Str(format!("Close the {name} gap"))),
        (ctext("date"), Canon::Str(when)),
        (ctext("minutes_per_day"), Canon::Int(30i64.into())),
    ]);
    Some((id, text, why, data))
}

fn complete_proposals(
    signals: &careerbrew_day::done_elsewhere::Signals,
    items: &mut [Canon],
    proposed: &[(String, Canon)],
    created: &str,
) -> Option<(usize, usize)> {
    use careerbrew_setup::value::{from_canon, to_canon};
    let now = careerbrew_vault::clock::aware_at(created)?
        .with_timezone(&chrono::Utc)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let (mut expired, mut maybe) = (0, 0);
    for item in items {
        if cstr(item, "status")? != "open" || cstr(item, "type") != Some("proposal") {
            continue;
        }
        let kind = match cstr(item, "kind") {
            Some(kind @ ("agent-task" | "plugin" | "new-task")) => kind,
            _ => continue,
        };
        match super::rust14::get(item, "keep") {
            Some(Canon::Bool(true)) => continue,
            Some(Canon::Bool(false)) | None => {}
            _ => return None,
        }
        let made = cstr(item, "created_at")?;
        let signal = if kind == "agent-task" {
            let id = cstr(item, "id")?;
            let (_, task) = proposed.iter().find(|(key, _)| key == id)?;
            signals.completion(&from_canon(task), made, &now)?
        } else {
            let data = from_canon(super::rust14::get(item, "data")?);
            signals.item_completion(kind, &data, cstr(item, "why")?, made, &now)?
        };
        let Canon::Map(fields) = item else {
            return None;
        };
        if signal.get("maybe_done").is_none() {
            fields.retain(|(key, _)| *key != ctext("maybe_done"));
        }
        if let Some(reason) = signal.get("expired") {
            set_key(fields, "status", ctext("expired"));
            set_key(fields, "expired", to_canon(reason));
            expired += 1;
        } else if let Some(reason) = signal.get("maybe_done") {
            set_key(fields, "maybe_done", to_canon(reason));
            maybe += 1;
        }
    }
    Some((expired, maybe))
}

const TICKET_LOOKUP_FAILED: &str =
    "Ticket lookup failed. Kept saved ticket suggestions. Retry careerbrew day inbox.";

/// The Jira search of one source, checked and ready to send.
struct TicketSearch {
    transport: careerbrew_sources::transport::Transport,
    url: String,
    reference: String,
    email: String,
    allowed: Option<Vec<String>>,
}

impl TicketSearch {
    /// Every check of the source that can hand over to Python. It reads no
    /// credential and sends nothing. `Some(None)` is a source Python gets no
    /// ticket from, also when the policy denies Jira.
    fn check(config: &Canon) -> Option<Option<TicketSearch>> {
        use careerbrew_sources::{allowed_hosts, http, transport};

        // Python stops on these before it asks for the token.
        let (Some(base), Some(reference)) = (cstr(config, "base_url"), cstr(config, "token"))
        else {
            return Some(None);
        };
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        if !policy["allowed_connectors"].is_null()
            && !policy["allowed_connectors"]
                .as_array()?
                .iter()
                .any(|kind| kind == "jira")
        {
            // Finish before reading a token, as in the Python fallback.
            return Some(None);
        }
        let transport = transport::Transport::from_env();
        if transport.requires_proxy_handoff() {
            return None;
        }
        let base = base.trim_end_matches('/');
        let url = format!("{base}/rest/api/3/search/jql?jql=assignee%20=%20currentUser()%20AND%20statusCategory%20!=%20Done&fields=summary&maxResults=50");
        let allowed = allowed_hosts().ok()?;
        http::check_host(&url, allowed.as_deref()).ok()?;
        // Python puts `str(email)` in the header when the value is truthy.
        let email = match super::rust14::get(config, "email") {
            Some(value) if careerbrew_day::inbox::truthy(value) => {
                careerbrew_day::py_str_ordered(value)?
            }
            _ => String::new(),
        };
        Some(Some(TicketSearch {
            transport,
            url,
            reference: reference.to_owned(),
            email,
            allowed,
        }))
    }

    /// The first installed Jira source provides assignments before inbox
    /// writes. It reads the token, which may run a password tool, and asks
    /// once, so the caller never hands over after it. An error names the
    /// Python class of an answer that cannot be listed.
    fn send(&self, ctx: &Ctx, tracked: &str) -> Result<Vec<(String, Pairs)>, &'static str> {
        use careerbrew_sources::{connectors, transport};

        // Read before the token, so a list that cannot be read sends nothing.
        let (terms, _) = ctx.scan_terms().ok_or("ValueError")?;
        let token = match transport::secret_waiting(&self.reference) {
            Ok(token) => token,
            Err(error) => {
                if error.class == "MissingSecretError" {
                    if let Ok(kind) = careerbrew_vault::secrets::backend_of(&self.reference) {
                        emit(ctx, "secret.missing", &[("source_kind", Field::Id(kind))]);
                    }
                }
                return Err("Unavailable");
            }
        };
        let headers = [("Authorization", connectors::jira_auth(&self.email, &token))];
        // Python's 30 seconds start at the request, after the password tool.
        let transport = self.transport.within(std::time::Duration::from_secs(30));
        let (answer, body) =
            match transport.get_json_text(&self.url, &headers, self.allowed.as_deref()) {
                Ok(answer) => answer,
                Err(_) => return Err("Unavailable"),
            };
        let ordered = careerbrew_vault::json_yaml::json_read(&body).ok();
        if !answer.is_object() {
            return Err("AttributeError");
        }
        // Only an actual list can withdraw saved suggestions (#3278).
        let issues = answer
            .get("issues")
            .and_then(Value::as_array)
            .ok_or("InvalidTicketList")?;
        let mut candidates = Vec::new();
        for (at, issue) in issues.iter().enumerate() {
            let fields = issue.as_object().ok_or("TypeError")?;
            let key = fields.get("key").ok_or("KeyError")?;
            // Python reads `(fields or {}).get` for each ticket, tracked or
            // not, so this comes before the tracked filter.
            let details = fields.get("fields");
            if careerbrew_day::truthy(details) && !details.is_some_and(Value::is_object) {
                return Err("AttributeError");
            }
            let key = key.as_str().ok_or("TypeError")?;
            if !tracked.contains(key) {
                // Python's text holds `str(summary or "")`; its title holds
                // `str(summary)`, so a null summary reads `None` there.
                let summary = issue["fields"].get("summary");
                let title = match summary {
                    Some(summary) => ordered
                        .as_ref()
                        .and_then(|answer| saved_summary(answer, at))
                        .and_then(careerbrew_day::py_str_ordered)
                        .or_else(|| careerbrew_day::py_str(summary))
                        .ok_or("ValueError")?,
                    None => String::new(),
                };
                let said = if careerbrew_day::truthy(summary) {
                    title.clone()
                } else {
                    String::new()
                };
                let item = inbox::assigned_ticket_item(key, &said, &title, &terms);
                candidates.push(item.map_err(|_| "ValueError")?);
            }
        }
        Ok(candidates)
    }
}

/// A saved open ticket item, as the candidate Jira would give for it: a
/// proposal with no origin.
fn saved_ticket(item: &Canon) -> Option<(String, Pairs)> {
    let Canon::Map(pairs) = item else {
        return None;
    };
    if cstr(item, "status")? != "open" || cstr(item, "kind")? != "new-task" {
        return None;
    }
    let mut fields = pairs.clone();
    fields.retain(|(key, _)| !matches!(key, Canon::Str(key) if key == "origin"));
    inbox::set_key(&mut fields, "type", ctext("proposal"));
    Some((cstr(item, "id")?.to_owned(), fields))
}

/// `row` with each truthy value of `keys` replaced by Python's `str()` of
/// it, taken while the object keys still have their saved order.
fn printed(row: &Canon, keys: &[&str]) -> Canon {
    let Canon::Map(pairs) = row else {
        return row.clone();
    };
    let pairs = pairs.iter().map(|(key, value)| {
        let wanted = matches!(key, Canon::Str(name) if keys.contains(&name.as_str()));
        let printed = (wanted && careerbrew_day::inbox::truthy(value))
            .then(|| careerbrew_day::py_str_ordered(value))
            .flatten();
        (
            key.clone(),
            printed.map_or_else(|| value.clone(), Canon::Str),
        )
    });
    Canon::Map(pairs.collect())
}

/// The feed rows for the rule finder, which names a place as Python prints it.
fn rule_places(saved: &[Canon]) -> Vec<Value> {
    saved
        .iter()
        .map(|row| {
            let row = printed(row, &["channel", "from", "source"]);
            careerbrew_setup::value::from_canon(&row)
        })
        .collect()
}

/// `issues[at].fields.summary` of an answer read with its key order.
fn saved_summary(answer: &Canon, at: usize) -> Option<&Canon> {
    fn get<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
        let Canon::Map(pairs) = value else {
            return None;
        };
        let pair = pairs
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == name));
        pair.map(|(_, value)| value)
    }
    let Canon::List(issues) = get(answer, "issues")? else {
        return None;
    };
    get(get(issues.get(at)?, "fields")?, "summary")
}

/// Refresh the promotion goal and ungrouped agent proposals.
/// Leave unsupported sources, grouping and learned order to Python.
fn day_inbox(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    if (show && !super::unowned::utf8_stdout()) || !super::rust18::same_repo() {
        return None;
    }
    let root = ctx.root.as_path();
    let at = super::rust18::py_now(ctx)?;
    let day = at.date_naive();
    let today = day.to_string();
    let context = vault_context()?;
    let store = context.store();
    let Some(owner_rules) = inbox_feed_rules(&store, root) else {
        let file = "work/feed-rules.yaml";
        let text = store
            .read_text(&root.join(file), None, false)
            .ok()
            .flatten();
        let line = text.as_deref().and_then(|text| {
            text.lines()
                .position(|l| l.starts_with('\t'))
                .map(|i| i + 1)
                .or_else(|| careerbrew_vault::damaged::line_of(text, "yaml", &["rules"]))
        });
        let place = match (line, text) {
            (Some(n), _) => format!("line {n}"),
            (_, Some(_)) => "line 1".to_owned(),
            _ => "item 1, key rules".to_owned(),
        };
        return Some(super::rust28c::damaged_stop(
            careerbrew_vault::damaged::message(
                file,
                &place,
                "invalid rules YAML",
                "restore it from a backup",
            ),
        ));
    };
    if let Some(message) = careerbrew_day::saved_inputs::tasks(
        &store,
        root,
        careerbrew_day::saved_inputs::Reader::Inbox { show },
    ) {
        return Some(super::rust28c::damaged_stop(message));
    }
    if !dirs_ok(root, &["day"]) || !dirs_ok(root, &["work", "feed"]) {
        return None;
    }
    let path = root.join("day/inbox.json");
    let lock = root.join("day/inbox.lock");
    if !plain_or_absent(&lock) {
        return None;
    }
    let jira = if ctx.plugins_present() {
        let plugins = careerbrew_setup::redaction::installed()?;
        let sources = super::rust28b2_collect::plugin_sources(&store, &plugins)?;
        let mut jira = None;
        for (_, source) in sources {
            if cstr(&source, "kind")? == "jira" && jira.is_none() {
                jira = Some(source);
            }
        }
        jira
    } else {
        None
    };
    let jira = home_jira(&store, root)?.or(jira);
    let notices = notices(&store, root)?;
    readable_work(&store, root)?;
    let goals = watch::wants_goal(&store, ctx, &today)?;
    let (before, stored) = inbox_items(&store, &path)?;
    // Saved signal resets that Rust cannot count with hand over here, before
    // any request: Python reads more shapes than Rust does.
    let resets = inbox::signal_resets(&store, root).ok()?;
    if resets.is_some() {
        careerbrew_day::signals::inbox_counts(&stored, resets.as_ref(), at.to_utc()).ok()?;
    }
    let mut when = day;
    for _ in 0..90 {
        when = when.succ_opt()?;
    }
    let created = careerbrew_career::when::iso_seconds(&at);
    let mut fresh = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut proposed = Vec::new();
    // Open tasks with no competency: (id, title, who added it).
    let mut unmapped = Vec::new();
    let mut tracked = Vec::new();
    let results = store
        .read_jsonl(&root.join(careerbrew_day::results::relative(day)), false)
        .ok()?
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect::<Vec<_>>();
    let results = inbox::candidates::done_today(&results).ok()?;
    // Every saved term, for the cuts of the item texts. A list that cannot
    // be read stops here.
    let (all_terms, _) = ctx.scan_terms()?;
    let mut finished = Vec::new();
    let mut recorded = watch::Recorded::default();
    // The inbox reads no link and rewrites no task, so an old one is fine here.
    for task in task_list(&store, &root.join("work/tasks.yaml"), true)? {
        let task = Canon::Map(task);
        recorded.add(&task)?;
        // No `status` is an open task, as in `priorities.is_open`.
        let status = match super::rust14::get(&task, "status") {
            None => "open",
            Some(_) => cstr(&task, "status")?,
        };
        if status != "proposed" {
            // Python joins the open titles, so each one must be text.
            if status == "open" {
                let title = cstr(&task, "title")?;
                tracked.push(title.to_owned());
                if !results.is_empty() {
                    let tid = cstr(&task, "id")?;
                    finished.extend(
                        inbox::candidates::task_done(tid, title, &results, &all_terms).ok()?,
                    );
                }
                if unmapped_task(&task)? {
                    let tid = cstr(&task, "id")?;
                    if !ids.insert(tid.to_owned()) {
                        return None;
                    }
                    let source = match super::rust14::get(&task, "source") {
                        None | Some(Canon::Null) => "user",
                        Some(Canon::Str(s)) if s.is_empty() => "user",
                        Some(Canon::Str(s)) => s,
                        Some(_) => return None,
                    };
                    unmapped.push((tid.to_owned(), title.to_owned(), source.to_owned()));
                }
            }
            continue;
        }
        let tid = cstr(&task, "id")?;
        let title = cstr(&task, "title")?;
        let why = cstr(&task, "why")?;
        // A saved ID of any form is listed, as Python does; the view for an
        // agent without a business grant shows only `t` and digits.
        if cstr(&task, "source")? != "agent" || !ids.insert(tid.to_owned()) {
            return None;
        }
        // The list cannot print an ID with a line break. With a Jira source,
        // say so before Jira is asked, so Python asks it only once.
        if show && jira.is_some() && tid.contains(['\n', '\r']) {
            return None;
        }
        let (id, item) = inbox::agent_task_item(tid, title, why, &all_terms).ok()?;
        proposed.push((id.clone(), task));
        fresh.push((id, item));
    }
    // Python lists the finished tasks, then the reviewed asks, then the rest.
    let reviewed_at = finished.len();
    fresh.splice(0..0, finished);
    use careerbrew_setup::value::from_canon;
    let saved = store
        .read_jsonl(&careerbrew_feed::feed::events_path(root), false)
        .ok()?;
    let feed = saved.iter().map(from_canon).collect::<Vec<_>>();
    if feed.iter().any(|r| {
        r["id"].as_str().is_none()
            || r.get("agent_analysis").is_some_and(|review| {
                !(review["needs_user"].is_boolean()
                    && review["summary"].is_string()
                    && review["project"].is_string())
            })
    }) {
        return None;
    }
    let asks = careerbrew_feed::feed::open_asks_in(root, &feed, false).ok()?;
    let reviewed = inbox::candidates::reviewed_asks(&asks).ok()?;
    fresh.splice(reviewed_at..reviewed_at, reviewed);
    let rules = owner_rules.as_deref().unwrap_or_default();
    let suggested = inbox::candidates::feed_rules(&rule_places(&saved), &notices, rules).ok()?;
    if owner_rules.is_some() {
        fresh.extend(suggested);
    }
    let plugin_items = || {
        let rows = super::rust16::suggestion_rows(&store, root)?;
        let mut items = Vec::new();
        if !rows.is_empty() {
            let installed = careerbrew_setup::redaction::installed()?;
            for row in rows {
                let plugin = cstr(&row, "plugin")?;
                if installed.iter().any(|item| item.name == plugin) {
                    items.push(inbox::stored_plugin_item(&row).ok()?);
                }
            }
        }
        Some(items)
    };
    let start = fresh.len();
    fresh.extend(plugin_items()?);
    let plugin_range = start..fresh.len();
    let noted = store
        .read_jsonl(&root.join("work/evidence.jsonl"), false)
        .ok()?;
    let evidence = noted.iter().map(from_canon).collect::<Vec<_>>();
    // `config.get("inbox_expire_done")`, on by default. Python takes any
    // truthy value, so only a plain true or false is read here.
    let settings = super::rust18::read_map_yaml(&root.join("settings.yaml"))?;
    let expire = match settings.get("inbox_expire_done") {
        None => true,
        Some(value) => value.as_bool()?,
    };
    // The config writer saves an integer. A negative saved value fills no
    // slots, just as Python's comparison against the open count does.
    let question_limit = match settings.get("questions_per_day") {
        None => DEFAULT_QUESTIONS_PER_DAY,
        Some(value) => match python_count(value) {
            Some(limit) => limit,
            None => return cli_error(ctx, "day.inbox", "valueerror", NOT_A_COUNT),
        },
    };
    // Every file is read and checked before the Jira request, so a refusal
    // here does not make Python ask Jira a second time. Only an agent task,
    // a plugin suggestion or an assigned ticket is checked.
    let checks = jira.is_some()
        || fresh.iter().any(|(_, fields)| {
            let kind = fields.iter().find(|(key, _)| *key == ctext("kind"));
            matches!(
                kind,
                Some((_, Canon::Str(kind))) if matches!(kind.as_str(), "agent-task" | "plugin" | "new-task")
            )
        });
    let signals = if expire && checks {
        Some(careerbrew_day::done_elsewhere::Signals::load(
            &evidence,
            &feed,
            careerbrew_projects::zone::local_zone(root),
        )?)
    } else {
        None
    };
    let (proposed_sources, refs, has_projects) = project_sources(&store, root, &all_terms)?;
    // The assigned tickets go here, before the project sources.
    let tickets_at = fresh.len();
    fresh.extend(proposed_sources);
    let gap = top_gap(ctx, &at, Some(&evidence))?;
    if let (Some(passed), Some(gap)) = (goals, gap) {
        let (id, text, mut why, data) = goal_item(gap, when.to_string())?;
        if passed {
            why = watch::passed_why(&why)?;
        }
        fresh.push((
            id.clone(),
            vec![
                (ctext("id"), ctext(&id)),
                (ctext("type"), ctext("proposal")),
                (ctext("kind"), ctext("goal")),
                (ctext("text"), ctext(&text)),
                (ctext("why"), ctext(&why)),
                (ctext("data"), data),
            ],
        ));
    }
    // `inbox.candidates` asks these after the goal.
    if !results.is_empty() {
        let notes = noted
            .iter()
            .map(|row| from_canon(&printed(row, &["impact"])))
            .collect::<Vec<_>>();
        let notes = inbox::candidates::note_text(&notes).ok()?;
        let answered =
            |title: &str, link: &str| recorded.answers(&serde_json::json!({"url": link}), title);
        let asked = inbox::candidates::result_questions(
            &results,
            &notes,
            answered,
            &refs,
            has_projects,
            &all_terms,
        );
        fresh.extend(asked.ok()?);
    }
    fresh.extend(competency_questions(ctx, &unmapped)?);
    fresh.extend(memory_questions(&store, root)?);
    // As in inbox.regenerate, gather candidates and signals outside the lock.
    // Validate before creating a lock. A concurrent writer may change the
    // decisions while we wait, so merge into its version under the lock.
    // A plugin source file that cannot be read is named before any write.
    if let Err(inbox::Stop::Refuse(reason)) = inbox::open_view(&store, root, &stored, at.to_utc()) {
        if let Some(sentence) = super::rust16::saved_refusal(reason) {
            return cli_error(ctx, "day.inbox", "inboxerror", sentence);
        }
    }
    let view = |items: &[Canon]| inbox::open_view(&store, root, items, at.to_utc()).ok();
    let merge = |items, fresh: &[(String, Pairs)]| {
        merge_inbox(
            items,
            (fresh, resets.as_ref()),
            &proposed,
            signals.as_ref(),
            &created,
            args,
            (terms, show, &view, at.to_utc(), question_limit),
        )
    };
    let failed = || {
        cli_error(
            ctx,
            "day.inbox",
            "oserror",
            "could not refresh the inbox; check the saved inbox before retrying",
        )
    };
    // A saved inbox this port cannot merge hands over here, before the token
    // is read and Jira is asked. A saved open ticket stays in this dry merge,
    // as if Jira still gave it, so an odd one is found now.
    let mut dry = fresh.clone();
    if jira.is_some() {
        dry.extend(stored.iter().filter_map(saved_ticket));
    }
    let mut checked = merge(stored.clone(), &dry)?;
    let mut ticket_error = None;
    if let Some(config) = &jira {
        let search = TicketSearch::check(config)?;
        // From the token on, nothing goes to Python.
        let assigned = match search {
            Some(search) => search.send(ctx, &tracked.join(" ")),
            None => Ok(Vec::new()),
        };
        match assigned {
            Ok(assigned) => {
                fresh.splice(tickets_at..tickets_at, assigned);
                let Some(merged) = merge(stored, &fresh) else {
                    return failed();
                };
                checked = merged;
            }
            Err(error @ ("Unavailable" | "InvalidTicketList")) => ticket_error = Some(error),
            Err(_) => return failed(),
        }
    }
    let Ok(_lock) = careerbrew_vault::lock::acquire_exact(&lock) else {
        return failed();
    };
    let Some((current, latest)) = inbox_items(&store, &path) else {
        return failed();
    };
    // A plugin can be purged and reinstalled under the same name during
    // the request. Rebuild just its candidates under the Inbox lock.
    let Some(current_plugins) = plugin_items() else {
        return failed();
    };
    let plugins_changed = fresh[plugin_range.clone()] != current_plugins[..];
    if plugins_changed {
        fresh.splice(plugin_range, current_plugins);
    }
    let Refresh {
        body,
        stdout,
        open_count,
        expired_now,
        maybe,
    } = if current == before && !plugins_changed {
        checked
    } else {
        if ticket_error.is_some() {
            fresh.extend(latest.iter().filter_map(saved_ticket));
        }
        let Some(refreshed) = merge(latest, &fresh) else {
            return failed();
        };
        refreshed
    };
    if make_dirs(root, &["work", "feed"]).is_none()
        || store.prepare_write_key().is_err()
        || store.write_text(&path, &body).is_err()
    {
        return failed();
    }
    emit(
        ctx,
        "day.inbox",
        &[
            ("items", Field::Int(open_count)),
            ("status", Field::Id("ok")),
        ],
    );
    if expired_now + maybe > 0 {
        emit(
            ctx,
            "day.inbox.expire",
            &[
                ("expired", Field::Int(expired_now)),
                ("maybe", Field::Int(maybe)),
                ("status", Field::Id("ok")),
                ("story", Field::Id("us-74")),
            ],
        );
    }
    let mut outcome = done(stdout)?;
    if ticket_error == Some("InvalidTicketList") {
        outcome.stderr = format!("error: {TICKET_LOOKUP_FAILED}\n");
        outcome.code = 2;
    } else if ticket_error.is_some() {
        outcome.stderr = "note: Jira unavailable. Kept saved ticket suggestions.\n".into();
    }
    Some(outcome)
}

/// `inbox::open_view` over the merged items: the open items and their groups.
type OpenView<'a> = &'a dyn Fn(&[Canon]) -> Option<(Vec<Canon>, Vec<Canon>)>;

struct Refresh {
    body: String,
    stdout: String,
    open_count: usize,
    expired_now: usize,
    maybe: usize,
}

/// `inbox._merge` of `stored` with the `fresh` candidates, less the check
/// of what is done elsewhere. None refuses what Python could order or
/// update another way.
fn merge_fresh(
    stored: Vec<Canon>,
    fresh: &[(String, Pairs)],
    resets: Option<&Canon>,
    created: &str,
    utc: chrono::DateTime<chrono::Utc>,
    question_limit: usize,
) -> Option<Vec<Canon>> {
    use careerbrew_day::signals;
    let counts = signals::inbox_counts(&stored, resets, utc).ok()?;
    let mut ordered = Vec::new();
    for (id, fields) in fresh {
        let key = signals::key(&Canon::Map(fields.clone())).ok()?;
        let muted = signals::muted(counts.get(&key), utc);
        ordered.push((signals::weight_of(counts.get(&key)), id, fields, muted));
    }
    ordered.sort_by(|left, right| right.0.total_cmp(&left.0));
    let mut items = Vec::new();
    for item in stored {
        let id = cstr(&item, "id")?;
        let status = cstr(&item, "status")?;
        if status != "open" {
            items.push(item);
        } else if let Some((_, fields)) = fresh.iter().find(|(key, _)| key == id) {
            let fields = Canon::Map(fields.clone());
            if cstr(&item, "type") != cstr(&fields, "type")
                || cstr(&item, "kind") != cstr(&fields, "kind")
                || cstr(&item, "origin") != cstr(&fields, "origin")
                || super::rust14::get(&item, "group").is_some()
            {
                return None;
            }
            items.push(item);
        }
    }
    let mut asked = items
        .iter()
        .filter(|i| cstr(i, "status") == Some("open") && cstr(i, "type") == Some("question"))
        .count();
    for (_, id, fields, muted) in ordered {
        let new = !items.iter().any(|i| cstr(i, "id") == Some(id));
        if new && cstr(&Canon::Map(fields.clone()), "type") == Some("question") {
            if asked >= question_limit || muted {
                continue;
            }
            asked += 1;
        }
        (items, _) = inbox::offer(&items, fields, id, created.to_owned()).ok()?;
    }
    Some(items)
}

fn merge_inbox(
    stored: Vec<Canon>,
    (fresh, resets): (&[(String, Pairs)], Option<&Canon>),
    proposed: &[(String, Canon)],
    signals: Option<&careerbrew_day::done_elsewhere::Signals>,
    created: &str,
    args: &Parsed,
    (terms, show, view, utc, question_limit): (
        &[String],
        bool,
        OpenView,
        chrono::DateTime<chrono::Utc>,
        usize,
    ),
) -> Option<Refresh> {
    let mut items = merge_fresh(stored, fresh, resets, created, utc, question_limit)?;
    let (expired_now, maybe) = match signals {
        Some(signals) => complete_proposals(signals, &mut items, proposed, created)?,
        None => (0, 0),
    };
    let (open, groups) = view(&items)?;
    let expired = items
        .iter()
        .filter(|i| cstr(i, "status") == Some("expired"))
        .count()
        .min(EXPIRED_SHOWN);
    let body = inbox::inbox_json(&items).ok()?;
    // `getattr(a, "group", None) or ""`: an empty value is no group.
    let group = args.text("group").filter(|g| !g.is_empty());
    let mut stdout = inbox_lines(&open, &groups, group, show, terms, INBOX_LIMIT)?;
    if expired > 0 && group.is_none() {
        stdout.push_str(&say_text(
            &format!(
                "done elsewhere: {expired} suggestion(s) hidden because their source shows them done (careerbrew day reopen <id> brings one back)"
            ),
            terms,
        ));
    }
    if open.is_empty() {
        stdout.push_str(&say_text("nothing to decide or answer", terms));
    }
    Some(Refresh {
        body,
        stdout,
        open_count: open.len(),
        expired_now,
        maybe,
    })
}

/// `not t.get("competencies")`. None refuses a value of another type.
fn unmapped_task(task: &Canon) -> Option<bool> {
    match super::rust14::get(task, "competencies") {
        None | Some(Canon::Null) => Some(true),
        Some(Canon::List(items)) => Some(items.is_empty()),
        Some(Canon::Str(text)) => Some(text.is_empty()),
        Some(_) => None,
    }
}

/// The competency questions of `inbox.candidates`: one for each open task
/// with no competency. `top_gap` has checked the ladder.
fn competency_questions(
    ctx: &Ctx,
    tasks: &[(String, String, String)],
) -> Option<Vec<(String, Pairs)>> {
    if tasks.is_empty() {
        return Some(Vec::new());
    }
    // A list that cannot be read stops here. Overlapping terms are joined by
    // the cut, so they are all given to it.
    let (terms, _) = ctx.scan_terms()?;
    let settings = super::rust18::read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let ladder = match settings.get("ladder") {
        None => "generic-swe",
        Some(value) => value.as_str()?,
    };
    let lads = careerbrew_career::promo::ladders().ok()?;
    let known = lads
        .get(ladder)?
        .get("competencies")?
        .as_array()?
        .iter()
        .map(|c| c.get("id")?.as_str())
        .collect::<Option<std::collections::BTreeSet<_>>>()?;
    let known = known.into_iter().collect::<Vec<_>>().join(", ");
    let mut out = Vec::new();
    for (tid, title, source) in tasks {
        let digest = careerbrew_vault::helpers::digest(&[ctext("competency"), ctext(tid)]).ok()?;
        let id = format!("competency-{}", digest.get(..8)?);
        // `_full`: whitespace collapsed, at most 500 characters.
        let title =
            careerbrew_policy::outputs::cut(&careerbrew_day::words(title).join(" "), 500, &terms);
        let text = format!(
            "Which promotion competency does {tid} ({title}) show? Answer one or more of: {known} (comma-separated)"
        );
        let data = Canon::Map(vec![
            (ctext("task"), ctext(tid)),
            (ctext("source"), ctext(source)),
        ]);
        out.push((
            id.clone(),
            vec![
                (ctext("id"), ctext(&id)),
                (ctext("type"), ctext("question")),
                (ctext("kind"), ctext("competency")),
                (ctext("text"), ctext(&text)),
                (ctext("data"), data),
            ],
        ));
    }
    Some(out)
}

/// A printed text of one line. A text of more lines is not ported yet.
fn one_text<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    cstr(value, key).filter(|text| !text.contains(['\n', '\r']))
}

/// `_say_inbox` shows this many groups, and this many other items.
const INBOX_LIMIT: usize = 100;

/// `_say_inbox`: one line for each group, then each other item. A terminal
/// with no plugin also gets the texts, the links and what each answer does.
pub(super) fn inbox_lines(
    open: &[Canon],
    groups: &[Canon],
    group: Option<&str>,
    show: bool,
    terms: &[String],
    limit: usize,
) -> Option<String> {
    use super::rust14::{get, int};
    let member = |item: &Canon| {
        cstr(item, "group")
            .filter(|g| !g.is_empty())
            .map(str::to_owned)
    };
    let mut out = String::new();
    let mut more = None;
    let mut items: Vec<&Canon> = match group {
        Some(group) => {
            let items: Vec<&Canon> = open
                .iter()
                .filter(|i| member(i).as_deref() == Some(group))
                .collect();
            if items.is_empty() {
                return Some(say_text(
                    &format!("no open group {group} (see: careerbrew day inbox)"),
                    terms,
                ));
            }
            items
        }
        None => {
            for row in groups.iter().take(limit) {
                let id = cstr(row, "id")?;
                let count = int(get(row, "count"))?;
                let label = if show {
                    one_text(row, "label")?
                } else {
                    cstr(row, "kind")?
                };
                out.push_str(&say_text(
                    &format!("group    {id:<20} {label}  ({count} alike: careerbrew day accept-all {id} or careerbrew day dismiss-all {id})"),
                    terms,
                ));
                if show {
                    let why = one_text(row, "why")?;
                    let from = one_text(row, "added_by")?;
                    let accept = one_text(row, "accept")?;
                    let dismiss = one_text(row, "dismiss")?;
                    out.push_str(&say_text(
                        &format!("         why: {why}\n         from: {from}\n         accept all: {accept}\n         dismiss all: {dismiss}\n         each: careerbrew day inbox --group {id}"),
                        terms,
                    ));
                }
            }
            open.iter().filter(|i| member(i).is_none()).collect()
        }
    };
    // One group is listed whole.
    if group.is_none() && items.len() > limit {
        more = Some((items.len() - limit, items.len()));
        items.truncate(limit);
    }
    for item in items {
        let id = cstr(item, "id")?;
        let kind = cstr(item, "type")?;
        let proposal = kind == "proposal";
        let verb = if proposal {
            "accept or dismiss"
        } else {
            "answer"
        };
        let text = if show {
            one_text(item, "text")?.to_owned()
        } else {
            let mut text = cstr(item, "kind")?.to_owned();
            if text == "agent-task" {
                let task = get(item, "data").and_then(|d| cstr(d, "task"));
                if let Some(task) = task.filter(|t| {
                    t.strip_prefix('t')
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                }) {
                    text = format!("{text} {task}");
                }
            }
            text
        };
        out.push_str(&say_text(
            &format!("{kind:<8} {id:<20} {text}  ({verb})"),
            terms,
        ));
        if !(show && proposal) {
            continue;
        }
        let why = one_text(item, "why")?;
        let from = one_text(item, "added_by")?;
        out.push_str(&say_text(
            &format!("         why: {why}\n         from: {from}"),
            terms,
        ));
        match get(item, "links") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(links)) => {
                for link in links {
                    let (label, url) = (one_text(link, "label")?, one_text(link, "url")?);
                    let line = if label == url {
                        format!("         link: {url}")
                    } else {
                        format!("         link: {label} {url}")
                    };
                    out.push_str(&say_text(&line, terms));
                }
            }
            Some(_) => return None,
        }
        if let Some(done) = get(item, "maybe_done").filter(|d| inbox::truthy(d)) {
            let what = one_text(done, "what")?;
            out.push_str(&say_text(&format!("         maybe done: {what}"), terms));
        }
        let accept = one_text(item, "accept")?;
        let dismiss = one_text(item, "dismiss")?;
        out.push_str(&say_text(
            &format!("         accept: {accept}\n         dismiss: {dismiss}"),
            terms,
        ));
    }
    if let Some((rest, total)) = more {
        out.push_str(&say_text(
            &format!("... {rest} more of {total} open (careerbrew day inbox)"),
            terms,
        ));
    }
    Some(out)
}

// ---------- wave 9: work task (an agent's proposal) ----------

/// The characters whose NFKC form holds `/`, `?`, `#`, `@` or `:`, which
/// `urlsplit` refuses in an address (`_checknetloc`).
const HIDES_A_SEPARATOR: &[char] = &[
    '\u{2047}', '\u{2048}', '\u{2049}', '\u{2100}', '\u{2101}', '\u{2105}', '\u{2106}', '\u{2a74}',
    '\u{fe13}', '\u{fe16}', '\u{fe55}', '\u{fe56}', '\u{fe5f}', '\u{fe6b}', '\u{ff03}', '\u{ff0f}',
    '\u{ff1a}', '\u{ff1f}', '\u{ff20}',
];

/// `priorities.is_web`: an http(s) address with a host, as `urlsplit` reads it.
fn is_web(url: &str) -> bool {
    // `strip`, then `urlsplit` drops leading controls and every tab or newline.
    let url: String = url
        .trim_matches(py_space)
        .trim_start_matches(|c| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let known = ["http", "https"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known));
    let Some(rest) = rest.strip_prefix("//").filter(|_| known) else {
        return false;
    };
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (open, close) = (netloc.contains('['), netloc.contains(']'));
    if open != close || netloc.contains(HIDES_A_SEPARATOR) {
        return false;
    }
    let host = netloc.rsplit('@').next().unwrap_or("");
    let bracketed = host.split_once('[');
    let name = match bracketed {
        Some((_, inner)) => inner.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    // `_check_bracketed_netloc`: it also runs for brackets before the `@`.
    if open {
        if let Some((before, inner)) = bracketed {
            let after = inner.split_once(']').map_or("", |(_, after)| after);
            if !before.is_empty() || !(after.is_empty() || after.starts_with(':')) {
                return false;
            }
        }
        if !bracket_host(name) {
            return false;
        }
    }
    !name.is_empty()
}

/// `_check_bracketed_host`: an IPv6 address, or an `IPvFuture` one.
fn bracket_host(name: &str) -> bool {
    if let Some(future) = name.strip_prefix(['v', 'V']) {
        return future.split_once('.').is_some_and(|(hex, rest)| {
            !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) && !rest.is_empty()
        });
    }
    let (address, zone) = match name.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (name, None),
    };
    zone.is_none_or(|zone| !zone.is_empty() && !zone.contains('%'))
        && address.parse::<std::net::Ipv6Addr>().is_ok()
}

/// `priorities.parse_link`: the label, the url, and whether the web app shows
/// the url as a link.
fn task_link(value: &str, terms: &[String]) -> (String, String, bool) {
    // `" ".join(value.split())`.
    let value = value
        .split(py_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let (label, url) = if is_web(&value) {
        ("", value.as_str())
    } else {
        match value.split_once('=') {
            Some((label, rest)) if !label.trim().is_empty() && is_web(rest) => {
                (label.trim(), rest.trim())
            }
            _ => ("", value.as_str()),
        }
    };
    let url = careerbrew_policy::outputs::uncut(url, 300, terms);
    let web = is_web(&url);
    (careerbrew_policy::outputs::cut(label, 80, terms), url, web)
}

/// `priorities.load()` (copied from `rust09`,
/// which keeps it private): the tasks when the file is absent, or both
/// sides read its text alike (`safe_dump` text, or `plain_document`), a mapping
/// whose `tasks` is a list of mappings, each with an `id` and no old `link`
/// (which `_migrate` would rewrite).
/// `old_link` takes a text `link` from an earlier version, for a caller that
/// does not write the file.
fn task_list(store: &Store, path: &Path, old_link: bool) -> Option<Vec<Pairs>> {
    use super::rust10::work;
    let Some(raw) = work::read_text(store, path)? else {
        return Some(Vec::new());
    };
    let value = careerbrew_vault::json_yaml::yaml_read(&raw).ok()?;
    if crate::pyyaml::safe_dump(&value)? != raw
        && !careerbrew_vault::json_yaml::plain_document(&raw, &value)
    {
        return None;
    }
    let Canon::Map(top) = value else {
        return None;
    };
    if !work::keys_unique(&top) {
        return None;
    }
    match work::get(&top, "tasks") {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => {
            let mut out = Vec::new();
            for item in items {
                let Canon::Map(t) = item else { return None };
                if !work::keys_unique(t)
                    || work::get(t, "id").is_none()
                    || work::get(t, "link").is_some_and(|link| {
                        !old_link || !matches!(link, Canon::Str(_) | Canon::Null)
                    })
                {
                    return None;
                }
                out.push(t.clone());
            }
            Some(out)
        }
        Some(_) => None,
    }
}

fn done_code(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// Add an owner's task or save an agent proposal with its inbox item.
/// The owner check runs before either file can be written.
fn work_task(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use super::record_state;
    use super::rust10::work;
    let owner = ctx.owner_input();
    let source = args
        .text("source")
        .filter(|source| !source.is_empty())
        .unwrap_or(if owner { "user" } else { "agent" });
    if source == "user" && !owner {
        return done_code(
            "only you add tasks directly: agents pass --source agent --why \"...\" and the task waits in your inbox\n".into(),
            3,
        );
    }
    if !matches!(source, "agent" | "user") {
        return None;
    }
    let agent = source == "agent";
    let title = args.text("title")?;
    let competencies = args.text("competencies").unwrap_or("");
    let due = args.text("due");
    let why = args.text("why").unwrap_or("");
    let (Some(impact), Some(urgency)) = (args.int("impact"), args.int("urgency")) else {
        return None;
    };
    let crate::args::Value::Number(raw_hours) = args.get("hours") else {
        return None;
    };
    let given = args.list("link");
    let mut links = Vec::new();
    let mut stdout = String::new();
    for value in given {
        let (label, url, web) = task_link(value, terms);
        if !web {
            stdout.push_str(&format!(
                "warning: --link {} is not a full http(s):// URL, so the web app shows it as text, not a link (fix: pass the whole address, like https://..., or LABEL=https://...)\n",
                careerbrew_career::py::repr(value)
            ));
        }
        // Python keeps no link for a blank value.
        if !url.is_empty() {
            links.push((label, url, web));
        }
    }
    if given.len() > 8 {
        stdout.push_str(&format!(
            "warning: a task keeps 8 links; the last {} were left out\n",
            given.len() - 8
        ));
    }
    links.truncate(8);
    // The CLI warns about links before priorities.add checks the date and hours.
    let reject = |message: &str| {
        let mut out = cli_error(ctx, "work.task", "valueerror", message)?;
        out.stdout.insert_str(0, &stdout);
        Some(out)
    };
    // Python checks the date before the hours, and takes every ISO form.
    if let Some(due) =
        due.filter(|d| !d.is_empty() && careerbrew_day::planner::iso_date(d).is_none())
    {
        return reject(&format!(
            "due must be a date like 2026-10-21, not {}",
            careerbrew_career::py::repr(due)
        ));
    }
    let hours = match super::rust09::hours(raw_hours)? {
        Ok(hours) => hours,
        Err(message) => return reject(&message),
    };
    let context = vault_context()?;
    let store = context.store();
    let root = ctx.root.as_path();
    let tasks_path = root.join("work/tasks.yaml");
    let task_error = || {
        Some(record_state::refused(
            "task records",
            "check or restore work/tasks.yaml, then retry",
        ))
    };
    if !record_state::usable(root, &tasks_path) {
        return task_error();
    }
    let why = careerbrew_career::py::strip(why);
    if agent && why.is_empty() {
        make_dirs(root, &["work"])?;
        let mut out = cli_error(
            ctx,
            "work.task",
            "valueerror",
            "an agent-added task needs --why (what made you add it)",
        )?;
        out.stdout = stdout + &out.stdout;
        return Some(out);
    }
    let settings = work::read_map_yaml(&store, &root.join("settings.yaml"))?;
    let added_at = careerbrew_career::when::iso_seconds(&work::clock(&settings)?.at);
    let inbox = root.join("day/inbox.json");
    let lock = root.join("day/inbox.lock");
    let task_lock = careerbrew_vault::lock::lock_path(&tasks_path);
    let lock_error = |record| {
        Some(record_state::refused(
            record,
            "check that the lock is a regular file and its directory is writable, then retry",
        ))
    };
    if !record_state::usable(root, &task_lock) {
        return lock_error("the task record lock");
    }
    // A file of another shape reads as "no tasks", and the save would drop it.
    let text = super::rust10::work::read_text(&store, &tasks_path)
        .flatten()
        .unwrap_or_default();
    let wrong = careerbrew_vault::json_yaml::yaml_read(&text)
        .ok()
        .and_then(|value| careerbrew_projects::priorities::wrong_shape(&value, &text));
    if let Some(message) = wrong {
        return reject(&message);
    }
    // Python reads an old `link` field as `links`, and saves the new shape.
    let read_tasks = || {
        let mut tasks = task_list(&store, &tasks_path, true)?;
        for task in &mut tasks {
            careerbrew_day::inbox::migrate_task_link(task, root).ok()?;
        }
        Some(tasks)
    };
    // Look before the first lock: a form this reader does not take goes to
    // Python while nothing is written.
    if read_tasks().is_none() {
        return super::rust09::damaged_task_records(ctx);
    }
    // `None`: the inbox is damaged. Python saves the task before it opens the
    // inbox, so the task is still saved then.
    let inbox_state = if agent {
        if !record_state::usable(root, &lock) {
            return lock_error("the task inbox lock");
        }
        // Inbox decisions also take the inbox lock first, then the task lock.
        let Ok(inbox_lock) = careerbrew_vault::lock::acquire_exact(&lock) else {
            return lock_error("the task inbox lock");
        };
        let readable =
            record_state::usable(root, &inbox) && store.read_text(&inbox, None, false).is_ok();
        let stored = if readable {
            inbox_items(&store, &inbox).map(|(_, stored)| stored)
        } else {
            None
        };
        Some((inbox_lock, stored))
    } else {
        None
    };
    let Ok(_task_lock) = careerbrew_projects::priorities::lock_tasks(root) else {
        return lock_error("the task record lock");
    };
    let Some(mut tasks) = read_tasks() else {
        return task_error();
    };
    // The locks exist from here: each failure ends here and never hands over.
    let Some(tid) = careerbrew_projects::priorities::next_id(tasks.iter().filter_map(|task| {
        match work::get(task, "id") {
            Some(Canon::Str(id)) => Some(id.as_str()),
            _ => None,
        }
    })) else {
        return task_error();
    };
    let why = careerbrew_policy::outputs::cut(why, 300, &ctx.say_terms().unwrap_or_default());
    let link_list: Vec<Canon> = links
        .iter()
        .map(|(label, url, _)| {
            Canon::Map(vec![
                (ctext("label"), ctext(label)),
                (ctext("url"), ctext(url)),
            ])
        })
        .collect();
    let comps: Vec<Canon> = if competencies.is_empty() {
        Vec::new()
    } else {
        competencies.split(',').map(ctext).collect()
    };
    tasks.push(vec![
        (ctext("id"), ctext(&tid)),
        (ctext("title"), ctext(title)),
        (ctext("impact"), Canon::Int(impact.into())),
        (ctext("urgency"), Canon::Int(urgency.into())),
        (ctext("estimate_h"), Canon::Float(hours)),
        (ctext("competencies"), Canon::List(comps)),
        (ctext("due"), due.map_or(Canon::Null, ctext)),
        (
            ctext("status"),
            ctext(if agent { "proposed" } else { "open" }),
        ),
        (ctext("source"), ctext(source)),
        (ctext("added_at"), ctext(&added_at)),
        (ctext("why"), Canon::Str(why.clone())),
        (ctext("links"), Canon::List(link_list)),
    ]);
    let Some(tasks_text) = crate::pyyaml::safe_dump(&Canon::Map(vec![(
        ctext("tasks"),
        Canon::List(tasks.into_iter().map(Canon::Map).collect()),
    )])) else {
        return task_error();
    };
    let web_links = links.iter().filter(|l| l.2).count();
    let saved_event = || {
        emit(
            ctx,
            "work.task",
            &[
                ("links", Field::Int(links.len())),
                ("source_kind", Field::Id(source)),
                ("status", Field::Id(if agent { "proposed" } else { "open" })),
                ("story", Field::Id("us-70")),
                ("web_links", Field::Int(web_links)),
            ],
        );
    };
    let Some((_inbox_lock, stored)) = inbox_state else {
        if store.write_text(&tasks_path, &tasks_text).is_err() {
            return task_error();
        }
        saved_event();
        stdout.push_str(&format!("added {tid}\n"));
        return done_code(stdout, 0);
    };
    let offered = stored.and_then(|stored| {
        let (iid, item) = inbox::agent_task_item(&tid, title, &why, &ctx.scan_terms()?.0).ok()?;
        let (items, status) = inbox::offer(&stored, &item, &iid, added_at).ok()?;
        let body = careerbrew_vault::json_yaml::json_write(&Canon::Map(vec![(
            ctext("items"),
            Canon::List(items),
        )]))
        .ok()?;
        Some((iid, status, body))
    });
    let Some((iid, status, body)) = offered else {
        if store.write_text(&tasks_path, &tasks_text).is_err() {
            return task_error();
        }
        saved_event();
        let mut out = record_state::refused(
            "the task inbox",
            &format!(
                "task {tid} is saved in work/tasks.yaml, so do not add it again; check or restore day/inbox.json"
            ),
        );
        // `lines` hides the terms on stdout only.
        out.stderr = super::say_text(out.stderr.trim_end_matches('\n'), terms);
        return Some(out);
    };
    let saved = if status == "decided" {
        store.write_text(&tasks_path, &tasks_text)
    } else {
        store.write_text_pair((&tasks_path, &tasks_text), (&inbox, &body))
    };
    if saved.is_err() {
        return Some(record_state::refused(
            "the task and its inbox proposal",
            "check access to the task and inbox files, then retry (breaks US-70)",
        ));
    }
    saved_event();
    emit(
        ctx,
        "day.inbox.suggest",
        &[
            ("source_kind", Field::Id("agent")),
            ("status", Field::Id(status)),
        ],
    );
    if status == "decided" {
        stdout.push_str(&format!(
            "proposed {tid} (added by agent): inbox {iid} was already decided\n"
        ));
    } else {
        stdout.push_str(&format!(
            "proposed {tid} (added by agent): it waits in the inbox until the owner accepts it (inbox {iid}; owner: careerbrew day accept {iid})\n"
        ));
    }
    done(stdout)
}

// ---------- wave 9: work promo (its ladder errors) ----------

/// `work promo` (`cmd_work_promo`) when `promo.assess` raises a
/// `LadderError` before it reads any evidence: an unknown ladder, or a
/// level the ladder lacks. `cli.main` then prints `error: <message>`, logs
/// `cli.error` and exits 2, with no write. A known ladder and level is
/// `rust25::serve_promo`'s; what it refuses goes to Python.
fn work_promo(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_career::{promo, py};
    if !super::rust18::same_repo() {
        return None;
    }
    let settings = super::rust18::read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let team = ctx.team_layers()?;
    let pick = |flag: &str, key: &str, default: &str| -> Option<String> {
        if let Some(text) = args.text(flag).filter(|t| !t.is_empty()) {
            return Some(text.to_owned());
        }
        match settings.get(key) {
            None => match team.get(key) {
                Some((Canon::Str(value), _)) => Some(value.clone()),
                Some(_) => None,
                None => Some(default.to_owned()),
            },
            Some(value) => value.as_str().map(str::to_owned),
        }
    };
    let ladder = pick("ladder", "ladder", "generic-swe")?;
    let level = pick("level", "target_level", "senior")?;
    if [&ladder, &level]
        .iter()
        .any(|value| value.chars().any(char::is_control))
        || ((!ladder.is_ascii() || !level.is_ascii()) && !super::unowned::utf8_stdout())
    {
        return None;
    }
    let lads = promo::ladders().ok()?;
    let mut ids = Vec::new();
    for (id, lad) in &lads {
        if lad.get("id")?.as_str()? != id || !printable(id) {
            return None;
        }
        ids.push(id.clone());
    }
    let message = match lads.get(&ladder) {
        None => format!("unknown ladder {ladder}; have {}", py::list_repr(&ids)),
        Some(lad) => {
            let levels: Vec<String> = lad
                .get("levels")?
                .as_array()?
                .iter()
                .map(|v| v.as_str().filter(|t| printable(t)).map(str::to_owned))
                .collect::<Option<_>>()?;
            if levels.contains(&level) {
                return None;
            }
            format!("level {level} not in {}", py::list_repr(&levels))
        }
    };
    args.accept(&["show"]); // An error shows no document.
    cli_error(ctx, "work.promo", "laddererror", &message)
}

fn feed_pending(ctx: &Ctx) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    let rows = vault_context()?
        .store()
        .read_jsonl(&ctx.root.join("work/feed/events.jsonl"), false)
        .ok()?;
    let mut pending = Vec::new();
    for row in &rows {
        if super::rust14::get(row, "agent_analysis").is_none() {
            pending.push((cstr(row, "at")?, cstr(row, "id")?, row));
        }
    }
    if !show {
        make_dirs(&ctx.root, &["work", "feed"])?;
        return done(format!("{} pending event(s)\n", pending.len()));
    }
    pending.sort_by_key(|&(at, id, _)| (at, id));
    let mut text = String::from("[");
    for (i, (_, _, row)) in pending.iter().enumerate() {
        if i != 0 {
            text.push_str(", ");
        }
        text.push('{');
        for key in ["id", "at", "source", "title"] {
            if key != "id" {
                text.push_str(", ");
            }
            crate::render::py_string(key, &mut text);
            text.push_str(": ");
            crate::render::py_string(cstr(row, key)?, &mut text);
        }
        text.push('}');
    }
    text.push_str("]\n");
    make_dirs(&ctx.root, &["work", "feed"])?;
    done(text)
}

fn feed_analyze(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let input;
    let raw = match args.text("json")? {
        "-" => {
            input = super::stdin_text()?;
            input.as_str()
        }
        text => text,
    };
    let refused = |message| cli_error(ctx, "work.feed", "feederror", message);
    match python_json(raw) {
        PyJson::Rejects => return refused("analysis must be a valid JSON object"),
        PyJson::Unknown => return None,
        PyJson::Reads => {}
    }
    if !raw
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return refused("analysis requires exactly summary, project and needs_user");
    }
    let input = careerbrew_vault::json_yaml::json_read(raw).ok()?;
    if !matches!(&input, Canon::Map(fields) if fields.len() == 3)
        || ["summary", "project", "needs_user"]
            .iter()
            .any(|key| super::rust14::get(&input, key).is_none())
    {
        return refused("analysis requires exactly summary, project and needs_user");
    }
    fn trim(value: &str) -> &str {
        value.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
    }
    let Some(summary) = cstr(&input, "summary")
        .filter(|value| value.chars().count() <= 500 && !trim(value).is_empty())
    else {
        return refused("summary must be nonempty text of at most 500 characters");
    };
    let project = cstr(&input, "project").filter(|value| value.chars().count() <= 120);
    let needs_user = super::rust14::get(&input, "needs_user");
    let (Some(project), Some(Canon::Bool(needs_user))) = (project, needs_user) else {
        return refused(
            "project must be text of at most 120 characters and needs_user must be a boolean",
        );
    };
    let review = Canon::Map(vec![
        (ctext("summary"), ctext(trim(summary))),
        (ctext("project"), ctext(trim(project))),
        (ctext("needs_user"), Canon::Bool(*needs_user)),
    ]);
    let vault = vault_context()?;
    let store = vault.store();
    let path = ctx.root.join("work/feed/events.jsonl");
    let lock_path = path.with_file_name(".lock");
    if !plain_or_absent(&path) || !plain_or_absent(&lock_path) {
        return None;
    }
    for row in store.read_jsonl(&path, false).ok()? {
        cstr(&row, "id")?;
    }
    make_dirs(&ctx.root, &["work", "feed"])?;
    let result = careerbrew_vault::lock::with_lock(&path, || {
        let mut rows = store.read_jsonl(&path, false).ok()?;
        for row in &mut rows {
            if cstr(row, "id")? != id {
                continue;
            }
            // JSON object order does not affect equality in Python. Rewriting
            // an identical review would also rotate the ciphertext.
            let old = super::rust14::get(row, "agent_analysis");
            let same = matches!(old, Some(Canon::Map(fields)) if fields.len() == 3)
                && ["summary", "project", "needs_user"].iter().all(|key| {
                    old.and_then(|v| super::rust14::get(v, key)) == super::rust14::get(&review, key)
                });
            if !same {
                let Canon::Map(fields) = row else {
                    return None;
                };
                set_key(fields, "agent_analysis", review);
                if store.write_jsonl(&path, &rows).is_err() {
                    return cli_error(ctx, "work.feed", "oserror", "cannot write feed analysis");
                }
            }
            return done("analysis stored\n".into());
        }
        cli_error(ctx, "work.feed", "feederror", "unknown feed event")
    });
    result
        .ok()
        .flatten()
        .or_else(|| cli_error(ctx, "work.feed", "oserror", "cannot write feed analysis"))
}

#[path = "rust13_watch.rs"]
pub(super) mod watch;

mod cycle {
    use super::super::rust14;
    use super::{cli_error, Canon, Context, Ctx, Outcome, Parsed, Path};
    use careerbrew_day::results;
    use careerbrew_feed::{feed, ComponentProvider, Declaration, Result};
    use careerbrew_live::{health, live::Provider};
    use serde_json::{json, Value};
    use std::collections::BTreeSet;

    struct Publish<'a> {
        ctx: &'a Ctx<'a>,
        terms: &'a [String],
    }

    impl ComponentProvider for Publish<'_> {
        fn declaration(&self, root: &Path) -> Result<Declaration> {
            Provider.declaration(root)
        }

        fn complete(&self, root: &Path, required: &[String], batch: &Value) -> Result<()> {
            health::complete_with(root, required, batch, |state| {
                // Use the IDs actually taken under the feed lock. Another
                // ingest can extend the batch after the read-only checks.
                let ids = batch["ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<BTreeSet<_>>();
                let mut days = BTreeSet::new();
                let mut items = Vec::new();
                let mut fresh = Vec::new();
                for row in feed::load(root)? {
                    if !row["id"].as_str().is_some_and(|id| ids.contains(id)) {
                        continue;
                    }
                    fresh.push(row.clone());
                    if row["evidence"] != true || row["personal"] == true {
                        continue;
                    }
                    let Some(day) = row["at"].as_str().and_then(careerbrew_day::local_day) else {
                        continue;
                    };
                    days.insert(day);
                    items.push(json!({
                        "id":row["id"], "at":row["at"], "title":row["title"],
                        "kind": if row["source"]=="pagerduty" {"pagerduty"} else {"feed"},
                        "feed_source":row["source"], "origin":row["origin"].as_str().unwrap_or("user"),
                    }));
                }
                for day in days {
                    results::append(root, &results::evidence_rows(&items, day), day)?;
                }
                rust14::publish_cycle_standup(self.ctx, self.terms, state, &fresh);
                Ok(())
            })
        }

        fn required_gaps(&self, root: &Path) -> Result<Vec<String>> {
            Provider.required_gaps(root)
        }

        fn track_fresh(&self, fresh: &[(Value, String)]) -> Result<()> {
            Provider.track_fresh(fresh)
        }
    }

    pub(super) fn run(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
        use rust14::{get, list, read_json, string};
        let root = &ctx.root;
        if !rust14::context_ok(ctx) || !rust14::event_version_ok() {
            return None;
        }
        let context = Context::from_env().ok()?;
        let store = context.store();
        rust14::standup_ready(root)?;
        let batch = store
            .read_json(&feed::cycle_path(root), Canon::Map(Vec::new()), false)
            .ok()?;
        if !matches!(batch, Canon::Map(_)) {
            return None;
        }
        for key in ["stored", "ids", "failed_sources"] {
            if let Some(items) = get(&batch, key) {
                if list(Some(items))?
                    .iter()
                    .any(|v| !matches!(v, Canon::Str(_)))
                {
                    return None;
                }
            }
        }
        let direct = read_json(root, "work/feed/direct-cycle.json")?;
        if let Some(n) = get(&direct, "cycles") {
            rust14::int(Some(n))?.checked_add(1)?;
        }
        if !matches!(direct, Canon::Map(_))
            || !matches!(read_json(root, "work/live/state.json")?, Canon::Map(_))
        {
            return None;
        }
        store
            .read_jsonl(&root.join("work/live/cycles.jsonl"), false)
            .ok()?;
        rust14::read_yaml(root, "work/live-sources.yaml")?;
        let declaration = Provider.declaration(root).ok()?;
        let require = args
            .text("require")
            .unwrap_or("")
            .split(',')
            .map(careerbrew_policy::text::strip)
            .filter(|s| !s.is_empty())
            .map(feed::source_name)
            .collect::<Result<Vec<_>>>();
        let require = match require {
            Ok(require) => require,
            Err(error) => return cli_error(ctx, "work.feed", "feederror", &error.message),
        };
        if declaration.required.is_empty() && require.is_empty() {
            return cli_error(ctx, "work.feed", "feederror", super::NO_REQUIRED);
        }
        let mut days = BTreeSet::new();
        for row in store.read_jsonl(&feed::events_path(root), false).ok()? {
            string(&row, "id")?;
            if matches!(get(&row, "evidence"), Some(Canon::Bool(true)))
                && !matches!(get(&row, "personal"), Some(Canon::Bool(true)))
            {
                string(&row, "title")?;
                string(&row, "source")?;
                days.insert(careerbrew_day::local_day(string(&row, "at")?)?);
            }
        }
        for day in days {
            store
                .read_jsonl(&root.join(results::relative(day)), false)
                .ok()?;
        }

        // The cycle lock and every write are below the last hand-over.
        match feed::mark_cycle(root, Some(&require), &Publish { ctx, terms }) {
            Err(e) => cli_error(ctx, "work.feed", &e.class.to_ascii_lowercase(), &e.message),
            Ok(result) => {
                let out = careerbrew_feed::cli::cycle_output(&result, args.flag("json"));
                Some(Outcome {
                    stdout: out["stdout"].as_str().unwrap_or_default().to_owned(),
                    stderr: String::new(),
                    code: out["exit"].as_i64().unwrap_or(2) as i32,
                    emit_event: true,
                })
            }
        }
    }
}
