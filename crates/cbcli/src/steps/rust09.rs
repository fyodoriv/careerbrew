//! Native CLI handlers owned by `rust-09` (see `steps/mod.rs`): `work
//! task-set` (`priorities.regrade`) and `work done` (`priorities.done`),
//! which rewrite `work/tasks.yaml`, and `work done` also appends one
//! `metrics.jsonl` row.
//!
//! They serve only inputs whose result is certain on both sides:
//! - `work/tasks.yaml` is absent, or its text is what `pyyaml::safe_dump`
//!   writes for the value it reads, or a hand-written text that
//!   `plain_document` reads to the same value (Python's rewrite formats it
//!   anew too). The value is a mapping whose `tasks` is a
//!   list of mappings, each with an `id`. Migrate a legacy `link` on load;
//! - every value they print is an int, a plain text, or a float whose
//!   `repr` this module writes the same way (0, or 0.001 to 1e15);
//! - every argument is printable ASCII, and the task id holds no quote
//!   or backslash (a `KeyError` prints its `repr`).
//!
//! Anything else returns None before any write, and Python runs it.
//!
//! `work priority show`, `set` and `remove` (`project_priority`) live in
//! the `priority` module below, with their own limits.
use super::rust10::work::{self, get, plain, quote, served, Pairs};
use super::{record_state, Ctx, Said};
use crate::args::{Parsed, Value};
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::PathBuf;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust09.rs`.
pub const COMMANDS: &[&str] = &[
    "work.task-set",
    "work.done",
    "work.priority.show",
    "work.priority.set",
    "work.priority.remove",
    "work.impact",
    "work.feed.pull",
    "work.review-ask",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-09",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name == "work.feed.pull" && ctx.plugin_installation_incomplete()? {
        return Some(Ctx::missing_plugin_files());
    }
    if name == "work.review-ask" {
        if let Some(stop) = ctx.incomplete_plugin_stop() {
            return Some(stop);
        }
    }
    if name == "work.review-ask" && args.text("url") == Some("waiting") {
        return waiting_reviews::run(ctx);
    }
    // Read before any write: `say` prints through `privacy.redact`.
    let terms = ctx.say_terms()?;
    let out = match name {
        "work.task-set" => task_set(args, ctx, false)?,
        "work.done" => done(args, ctx, false)?,
        "work.impact" => impact::run(args, ctx, false)?,
        "work.feed.pull" => no_sources::feed_pull(ctx).or_else(|| populated::pull(ctx))?,
        "work.review-ask" => {
            if let Some(outcome) = super::rust14::configured_review(args, ctx, &terms) {
                return Some(outcome);
            }
            no_sources::review_ask(args, ctx)?
        }
        "work.priority.show" | "work.priority.set" | "work.priority.remove" => {
            priority::run(name, args, ctx)?
        }
        _ => return None,
    };
    // Each line is one `say` text. A review ask's `error:` is one text that
    // can hold line breaks.
    let how = if name == "work.review-ask" && out.code == 2 {
        Said::One
    } else {
        Said::Lines
    };
    super::said(out, &terms, how)
}

const MAX_HOURS: f64 = 200.0;
const MAX_RATIO: f64 = 10.0;

/// `repr(float)` for the values this module prints, else None.
fn float_repr(value: f64) -> Option<String> {
    if !value.is_finite() || value < 0.0 || (value != 0.0 && !(1e-3..1e15).contains(&value)) {
        return None;
    }
    Some(careerbrew_career::py::float_repr(value))
}

/// `str(value)` for a stored value this module prints, else None.
fn shown(value: &Canon) -> Option<String> {
    match value {
        Canon::Int(n) => Some(n.to_string()),
        Canon::Float(f) => float_repr(*f),
        Canon::Str(s) if plain(s) => Some(s.clone()),
        _ => None,
    }
}

/// `cli.main` on a caught error: `error: <message>`, exit 2, one
/// `cli.error` row and no `cli.run` row.
pub(super) fn cli_error(ctx: &Ctx, command: &str, class: &str, message: &str) -> Option<Outcome> {
    work::emit(
        ctx,
        "cli.error",
        &[
            ("command", quote(command)),
            ("error", quote(class)),
            ("via", quote(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// The `KeyError` an unknown task raises, as `cli.main` prints it.
fn unknown_task(ctx: &Ctx, command: &str, id: &str) -> Option<Outcome> {
    cli_error(
        ctx,
        command,
        "keyerror",
        &format!("'unknown task {id} (see `careerbrew work plan`)'"),
    )
}

/// `priorities.hours(value)`: the hours, or the `ValueError` text.
pub(super) fn hours(text: &str) -> Option<Result<f64, String>> {
    let h: f64 = text.parse().ok()?;
    if h.is_finite() && (0.05..=MAX_HOURS).contains(&h) {
        return Some(Ok(h));
    }
    // From 1e-5 to 1e-4 Python writes an exponent and Rust does not.
    if (1e-5..1e-4).contains(&h.abs()) {
        return None;
    }
    let shown = careerbrew_career::py::float_repr(h);
    Some(Err(format!(
        "hours must be a number from 0.05 to 200, not {shown}"
    )))
}

fn number<'a>(args: &'a Parsed, name: &str) -> Option<Option<&'a str>> {
    match args.get(name) {
        Value::Missing => Some(None),
        Value::Number(text) => Some(Some(text)),
        _ => None,
    }
}

/// A task id this module may compare and print.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && plain(id) && !id.contains('\'') && !id.contains('"') && !id.contains('\\')
}

struct Tasks {
    path: PathBuf,
    vault: careerbrew_vault::transfer::Context,
    tasks: Vec<Pairs>,
}

/// `priorities.load()` when both sides read the file alike and no task needs
/// a migration.
fn load(ctx: &Ctx) -> Option<Tasks> {
    let vault = work::vault()?;
    let store = vault.store();
    let path = ctx.root.join("work").join("tasks.yaml");
    // Reads follow links, but must never open a pipe or a device.
    if path.metadata().is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let raw = work::read_text(&store, &path)?;
    drop(store);
    let tasks = match super::saved_yaml(raw.as_deref().unwrap_or_default())? {
        "" => Vec::new(),
        raw => {
            let raw = raw.replace("\r\n", "\n");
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
            match get(&top, "tasks") {
                None => Vec::new(),
                Some(Canon::List(items)) => {
                    let mut out = Vec::new();
                    for item in items {
                        let Canon::Map(t) = item else { return None };
                        if !work::keys_unique(t) || get(t, "id").is_none() {
                            return None;
                        }
                        let mut task = t.clone();
                        if get(t, "link").is_some() {
                            use careerbrew_setup::value::{from_canon, to_canon};
                            let mut migrated = from_canon(item);
                            careerbrew_projects::priorities::migrate_link(&mut migrated);
                            task.retain(|(k, _)| !matches!(k, Canon::Str(k) if k == "link"));
                            if let Some(links) = migrated.get("links") {
                                set(&mut task, "links", to_canon(links));
                            }
                        }
                        out.push(task);
                    }
                    out
                }
                Some(_) => return None,
            }
        }
    };
    Some(Tasks { path, vault, tasks })
}

/// `t["id"] == task_id`.
fn is_task(t: &Pairs, id: &str) -> bool {
    matches!(get(t, "id"), Some(Canon::Str(own)) if own == id)
}

/// `t[key] = value`: an existing key keeps its place, a new one goes last.
fn set(t: &mut Pairs, key: &str, value: Canon) {
    match t
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, old)) => *old = value,
        None => t.push((Canon::Str(key.to_owned()), value)),
    }
}

/// `priorities.save(tasks)`: the text `store.write_yaml` writes.
fn dump(tasks: &[Pairs]) -> Option<String> {
    let list = tasks.iter().cloned().map(Canon::Map).collect();
    crate::pyyaml::safe_dump(&Canon::Map(vec![(
        Canon::Str("tasks".into()),
        Canon::List(list),
    )]))
}

fn write(tasks: &Tasks, text: &str) -> Option<()> {
    let parent = tasks.path.parent()?;
    std::fs::create_dir_all(parent).ok()?;
    tasks.vault.store().write_text(&tasks.path, text).ok()
}

fn task_records_refusal() -> Outcome {
    record_state::refused(
        "task records",
        "check or restore work/tasks.yaml, then retry",
    )
}

fn task_lock_refusal() -> Outcome {
    record_state::refused(
        "the task record lock",
        "check access to the work directory, then retry",
    )
}

/// Only task-set and done require a link-free path. Impact replaces the
/// task file atomically, like Python, even when it is a link.
fn task_write_stop(ctx: &Ctx) -> Option<Outcome> {
    let path = ctx.root.join("work/tasks.yaml");
    if !record_state::usable(&ctx.root, &path) {
        return Some(task_records_refusal());
    }
    let lock = careerbrew_vault::lock::lock_path(&path);
    (!record_state::usable(&ctx.root, &lock)).then(task_lock_refusal)
}

/// Recompute after waiting for another writer. Once locked, never hand over.
fn locked_edit(ctx: &Ctx, edit: impl FnOnce() -> Option<Outcome>) -> Option<Outcome> {
    let Ok(_lock) = careerbrew_projects::priorities::lock_tasks(&ctx.root) else {
        return Some(task_lock_refusal());
    };
    Some(edit().unwrap_or_else(task_records_refusal))
}

// Valid legacy formats still use their parity route. Only unreadable or
// syntactically damaged records get a terminal refusal here.
pub(super) fn damaged_task_records(ctx: &Ctx) -> Option<Outcome> {
    let vault = work::vault()?;
    let path = ctx.root.join("work/tasks.yaml");
    if path.metadata().is_ok_and(|meta| !meta.is_file()) {
        return Some(task_records_refusal());
    }
    let damaged = match vault.store().read_text(&path, None, false) {
        // A second byte-order mark is not damage: Python reads such a file.
        Ok(Some(text)) => {
            !careerbrew_vault::json_yaml::stray_mark(&text)
                && careerbrew_vault::json_yaml::yaml_read(&text).is_err()
        }
        Ok(None) => false,
        Err(_) => true,
    };
    damaged.then(task_records_refusal)
}

// ---------- work task-set ----------

fn task_set(args: &Parsed, ctx: &Ctx, locked: bool) -> Option<Outcome> {
    let id = args.text("task")?;
    if !plain_id(id) {
        return None;
    }
    let (impact, urgency) = (args.int("impact"), args.int("urgency"));
    let given = |name| !matches!(args.get(name), Value::Missing);
    if (given("impact") && impact.is_none()) || (given("urgency") && urgency.is_none()) {
        return None;
    }
    let estimate = number(args, "hours")?;
    if impact.is_none() && urgency.is_none() && estimate.is_none() {
        return served(
            "nothing to change: pass --impact, --urgency, or --hours\n".into(),
            2,
        );
    }
    for (name, value) in [("impact", impact), ("urgency", urgency)] {
        if value.is_some_and(|v| !(1..=5).contains(&v)) {
            return cli_error(
                ctx,
                "work.task-set",
                "valueerror",
                &format!("{name} is 1 to 5"),
            );
        }
    }
    if let Some(stop) = task_write_stop(ctx) {
        return Some(stop);
    }
    let commit = || locked_edit(ctx, || task_set(args, ctx, true));
    let Some(mut tasks) = load(ctx) else {
        return damaged_task_records(ctx);
    };
    let Some(at) = tasks.tasks.iter().position(|t| is_task(t, id)) else {
        if !locked {
            return commit();
        }
        return unknown_task(ctx, "work.task-set", id);
    };
    let t = &mut tasks.tasks[at];
    if let Some(v) = impact {
        set(t, "impact", Canon::Int(v.into()));
    }
    if let Some(v) = urgency {
        set(t, "urgency", Canon::Int(v.into()));
    }
    if let Some(text) = estimate {
        match hours(text)? {
            Ok(h) => set(t, "estimate_h", Canon::Float(h)),
            Err(_) if !locked => return commit(),
            Err(message) => return cli_error(ctx, "work.task-set", "valueerror", &message),
        }
    }
    let line = format!(
        "{id}: impact {}, urgency {}, {}h (the plan and the ranks use it now)\n",
        shown(get(t, "impact")?)?,
        shown(get(t, "urgency")?)?,
        shown(get(t, "estimate_h")?)?
    );
    let text = dump(&tasks.tasks)?;
    if !locked {
        return commit();
    }
    if write(&tasks, &text).is_none() {
        return Some(task_records_refusal());
    }
    work::emit(
        ctx,
        "work.task",
        &[("action", quote("regrade")), ("status", quote("ok"))],
    );
    served(line, 0)
}

// ---------- work done ----------

/// `priorities.estimate(t)` for an int or float estimate (or none).
fn estimate(t: &Pairs) -> Option<f64> {
    let h = match get(t, "estimate_h") {
        None => 1.0,
        Some(Canon::Int(n)) => n.to_string().parse().ok()?,
        Some(Canon::Float(f)) => *f,
        Some(_) => return None,
    };
    Some(if h.is_finite() && h > 0.0 && h <= MAX_HOURS {
        h
    } else {
        1.0
    })
}

fn done(args: &Parsed, ctx: &Ctx, locked: bool) -> Option<Outcome> {
    use careerbrew_vault::atomic::StoreError;

    let id = args.text("id")?;
    let Value::Number(raw) = args.get("hours") else {
        return None;
    };
    if !plain_id(id) {
        return None;
    }
    let actual = match hours(raw)? {
        Ok(h) => h,
        Err(message) => return cli_error(ctx, "work.done", "valueerror", &message),
    };
    if let Some(stop) = task_write_stop(ctx) {
        return Some(stop);
    }
    let commit = || locked_edit(ctx, || done(args, ctx, true));
    let Some(mut tasks) = load(ctx) else {
        return damaged_task_records(ctx);
    };
    let Some(at) = tasks.tasks.iter().position(|t| is_task(t, id)) else {
        if !locked {
            return commit();
        }
        return unknown_task(ctx, "work.done", id);
    };
    let t = &mut tasks.tasks[at];
    if matches!(get(t, "status"), Some(Canon::Str(s)) if s == "done") {
        if !locked {
            return commit();
        }
        return cli_error(
            ctx,
            "work.done",
            "valueerror",
            &format!("task {id} is already done"),
        );
    }
    // Only a text status (or none) compares as Python does.
    if !matches!(get(t, "status"), None | Some(Canon::Str(_))) {
        return None;
    }
    let source = match get(t, "source") {
        None | Some(Canon::Null) => "user".to_owned(),
        Some(Canon::Str(s)) if s.is_empty() => "user".to_owned(),
        Some(Canon::Str(s)) if plain(s) => s.clone(),
        Some(_) => return None,
    };
    let settings = work::read_map_yaml(&tasks.vault.store(), &ctx.root.join("settings.yaml"))?;
    let clock = work::clock(&settings)?;
    let done_at = careerbrew_career::when::iso_seconds(&clock.at);
    set(t, "status", Canon::Str("done".into()));
    set(t, "actual_h", Canon::Float(actual));
    set(t, "done_at", Canon::Str(done_at.clone()));
    let planned = shown(get(t, "estimate_h")?)?;
    let ratio = MAX_RATIO.min(actual / estimate(t)?.max(0.25));
    let value = careerbrew_projects::python_round(ratio, 3);
    float_repr(value)?;
    let actual_text = float_repr(actual)?;
    let text = dump(&tasks.tasks)?;
    let metrics = ctx.root.join("metrics.jsonl");
    let row = careerbrew_setup::value::to_canon(&serde_json::json!({
        "at": done_at, "metric": "estimate_ratio", "source": source, "task": id, "value": value
    }));
    let store = tasks.vault.store();
    let refused = || {
        Some(record_state::refused(
            "the task and estimate metrics",
            "check or restore metrics.jsonl and work/tasks.yaml, then retry",
        ))
    };
    let metrics_lock = careerbrew_vault::lock::lock_path(&metrics);
    if !record_state::usable(&ctx.root, &metrics) || !record_state::usable(&ctx.root, &metrics_lock)
    {
        return refused();
    }
    if !locked {
        return commit();
    }
    let Ok(_metrics_lock) = careerbrew_vault::lock::acquire_exact(&metrics_lock) else {
        return refused();
    };
    let old = match store.read_text(&metrics, None, false) {
        Ok(old) => old,
        // Another key sealed the metrics: Python's message and `cli.error`
        // row, with the task left unsaved.
        Err(StoreError::Vault) => {
            let key = tasks.vault.key_file.display();
            let message = format!("cannot decrypt a data file: the key at {key} is not the one it was written with (fix: restore the key from your password manager)");
            return ctx
                .python_error("work.done", "vaulterror", &message)
                .or_else(refused);
        }
        Err(_) => return refused(),
    };
    let mut body = old.unwrap_or_default();
    if (!body.is_empty() && !body.ends_with('\n'))
        || body
            .lines()
            .filter(|line| !line.trim().is_empty())
            .any(|line| {
                !matches!(
                    careerbrew_vault::json_yaml::json_read(line),
                    Ok(Canon::Map(_))
                )
            })
    {
        return refused();
    }
    body.push_str(&careerbrew_vault::json_yaml::json_line(&row).ok()?);
    if store
        .write_text_pair((&tasks.path, &text), (&metrics, &body))
        .is_err()
    {
        return refused();
    }
    served(
        format!("done {id} ({actual_text}h vs {planned}h planned)\n"),
        0,
    )
}

/// `work impact` (`cmd_work_impact` over `priorities.record_impact`, and
/// `evidence.note` for a result).
///
/// It serves only these inputs, and refuses the rest before any write:
/// - every argument is printable ASCII (so `str.split()` and `[:300]` work
///   on spaces and bytes), and the task id is a `plain_id`;
/// - `work/tasks.yaml` is in the form `load` reads, and the matched task's
///   `expected_impact` and `measured_impact` are absent, null, or mappings
///   with printable text keys; the stored `evidence` is a list of printable
///   texts and the stored `result` a printable text;
/// - with a result: the task's `title` and its `competencies` are printable
///   ASCII texts (the note's id hashes the title).
///
/// One clock read gives both the measured `at` and the note's `at`; Python
/// reads the clock twice, microseconds apart (the same second unless the
/// run crosses a second boundary, which a pinned clock never does).
#[path = "waiting_reviews.rs"]
mod waiting_reviews;

mod impact {
    use super::super::rust10::work::{self, get, keys_unique, quote, served, Pairs};
    use super::super::Ctx;
    use super::{dump, is_task, load, plain_id, set, write};
    use crate::args::Parsed;
    use crate::Outcome;
    use careerbrew_career::{evidence, when};
    use careerbrew_vault::canon::Canon;

    const MAX_LINKS: usize = 8;

    fn python_space(c: char) -> bool {
        c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
    }

    fn line_text(text: &str) -> bool {
        !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    }

    /// `" ".join(text.split())[:300]` uses character counts.
    fn squeeze(text: &str, terms: &[String]) -> String {
        let joined = text
            .split(python_space)
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        careerbrew_policy::outputs::cut(&joined, 300, terms)
    }

    /// `dict(value or {})` for a stored impact mapping with printable keys.
    fn as_dict(value: Option<&Canon>) -> Option<Pairs> {
        match value {
            None | Some(Canon::Null) => Some(Vec::new()),
            Some(Canon::Map(pairs))
                if keys_unique(pairs)
                    && pairs
                        .iter()
                        .all(|(k, _)| matches!(k, Canon::Str(k) if line_text(k))) =>
            {
                Some(pairs.clone())
            }
            _ => None,
        }
    }

    /// The stored evidence links, when they are printable ASCII texts.
    fn links_of(got: &Pairs) -> Option<Vec<String>> {
        match get(got, "evidence") {
            None | Some(Canon::Null) => Some(Vec::new()),
            Some(Canon::List(items)) => items
                .iter()
                .map(|item| match item {
                    Canon::Str(s) if line_text(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            Some(_) => None,
        }
    }

    /// The stored result as text ("" when absent).
    fn result_of(got: &Pairs) -> Option<String> {
        match get(got, "result") {
            None | Some(Canon::Null) => Some(String::new()),
            Some(Canon::Str(s)) if line_text(s) => Some(s.clone()),
            Some(_) => None,
        }
    }

    /// The `ValueError` or `KeyError` that `cmd_work_impact` catches.
    fn fail(message: &str) -> Option<Outcome> {
        served(format!("error: {message} (breaks US-87)\n"), 2)
    }

    /// `list(t.get("competencies") or [])` as printable texts.
    fn competencies(t: &Pairs) -> Option<Vec<String>> {
        match get(t, "competencies") {
            None | Some(Canon::Null) => Some(Vec::new()),
            Some(Canon::List(items)) => items
                .iter()
                .map(|c| match c {
                    Canon::Str(s) if line_text(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            Some(_) => None,
        }
    }

    pub(super) fn run(args: &Parsed, ctx: &Ctx, locked: bool) -> Option<Outcome> {
        let id = args.text("task")?;
        let expected = args.text("expect")?;
        let who = args.text("who")?;
        let metric = args.text("metric")?;
        let result = args.text("result")?;
        let raw_links = args.list("evidence");
        let unsure = args.flag("not_sure");
        if !plain_id(id)
            || ![expected, who, metric, result]
                .iter()
                .all(|t| t.chars().all(|c| !c.is_control() || python_space(c)))
            || !raw_links
                .iter()
                .all(|t| line_text(t.trim_matches(python_space)))
        {
            return None;
        }
        let links_in: Vec<String> = raw_links
            .iter()
            .map(|x| x.trim_matches(python_space).to_owned())
            .filter(|x| !x.is_empty())
            .collect();
        if [expected, who, metric, result].iter().all(|t| t.is_empty()) && links_in.is_empty() {
            return fail(
                "nothing to record: pass --expect, --who, --metric, --result, or --evidence",
            );
        }
        let commit = || super::locked_edit(ctx, || run(args, ctx, true));
        let Some(mut tasks) = load(ctx) else {
            return super::damaged_task_records(ctx);
        };
        let Some(at) = tasks.tasks.iter().position(|t| is_task(t, id)) else {
            if !locked {
                return commit();
            }
            return fail(&format!("unknown task {id} (see `careerbrew work plan`)"));
        };
        let settings = work::read_map_yaml(&tasks.vault.store(), &ctx.root.join("settings.yaml"))?;
        let t = &mut tasks.tasks[at];
        let mut plan = as_dict(get(t, "expected_impact"))?;
        let mut got = as_dict(get(t, "measured_impact"))?;
        let mut links = links_of(&got)?;
        let mut shown_result = result_of(&got)?;
        // The note's inputs, checked before any write.
        let note = if result.is_empty() {
            None
        } else {
            let Some(Canon::Str(title)) = get(t, "title") else {
                return None;
            };
            if !line_text(title) {
                return None;
            }
            Some((title.clone(), competencies(t)?))
        };
        if !(expected.is_empty() && who.is_empty() && metric.is_empty()) {
            for (key, value) in [("hypothesis", expected), ("who", who), ("metric", metric)] {
                if !value.is_empty() {
                    set(
                        &mut plan,
                        key,
                        Canon::Str(squeeze(value, &ctx.say_terms().unwrap_or_default())),
                    );
                }
            }
            set(t, "expected_impact", Canon::Map(plan.clone()));
        }
        let mut stamp = String::new();
        if !result.is_empty() || !links_in.is_empty() {
            if !result.is_empty() {
                let prefix = if unsure && !result.starts_with("Not sure:") {
                    "Not sure: "
                } else {
                    ""
                };
                shown_result = format!(
                    "{prefix}{}",
                    squeeze(result, &ctx.say_terms().unwrap_or_default())
                );
                set(&mut got, "result", Canon::Str(shown_result.clone()));
            }
            // `dict.fromkeys([*stored, *new])`: stored duplicates go too.
            let mut merged: Vec<String> = Vec::new();
            for link in links.drain(..).chain(links_in) {
                if !merged.contains(&link) {
                    merged.push(link);
                }
            }
            merged.truncate(MAX_LINKS);
            links = merged;
            set(
                &mut got,
                "evidence",
                Canon::List(links.iter().cloned().map(Canon::Str).collect()),
            );
            stamp = when::iso_seconds(&work::clock(&settings)?.at);
            set(&mut got, "at", Canon::Str(stamp.clone()));
            set(t, "measured_impact", Canon::Map(got));
        }
        let mut keys: Vec<&str> = plan
            .iter()
            .filter_map(|(k, _)| match k {
                Canon::Str(k) => Some(k.as_str()),
                _ => None,
            })
            .collect();
        keys.sort_unstable();
        let names = if keys.is_empty() {
            "none".to_owned()
        } else {
            keys.join(", ")
        };
        let mut out = format!(
            "{id}: expected impact {} ({names}); measured {}, {} evidence link(s)\n",
            if plan.is_empty() { "not set" } else { "set" },
            if shown_result.is_empty() {
                "not yet"
            } else {
                "yes"
            },
            links.len()
        );
        if !shown_result.is_empty() {
            out.push_str("the daily update and promo evidence use the result now\n");
        }
        let text = dump(&tasks.tasks)?;
        let store = tasks.vault.store();
        if note.is_some() && store.encryption_enabled() {
            store.read_text(&evidence::path().ok()?, None, false).ok()?;
        }
        if !locked {
            return commit();
        }
        write(&tasks, &text)?;
        if let Some((title, tags)) = note {
            if evidence::note(&title, &tags, &shown_result, Some(&stamp), &links).is_err() {
                return super::cli_error(ctx, "work.impact", "oserror", "could not save evidence");
            }
            work::emit(ctx, "work.note", &[("status", quote("ok"))]);
        }
        work::emit(
            ctx,
            "work.task",
            &[("action", quote("impact")), ("status", quote("ok"))],
        );
        served(out, 0)
    }
}

/// `work priority show`, `set` and `remove`: `cmd_work_priority` over
/// `project_priority` and the `project_priority` setting (`config`).
///
/// Read supported settings and work records before saving a priority change.
mod priority {
    use super::super::rust05::{edit_setting, editable_settings};
    use super::super::rust10::work::{self, get, plain, quote, served, Pairs};
    use super::super::Ctx;
    use crate::args::{Parsed, Value};
    use crate::Outcome;
    use careerbrew_policy::text::{is_printable, is_space};
    use careerbrew_setup::value::from_canon;
    use careerbrew_vault::canon::Canon;
    use serde_json::{json, Map, Value as Json};

    const KEY: &str = "project_priority";

    const SAVED: &str = "saved: the PM update and the web app use it now; rebuild today's saved plan for `day next` with: careerbrew day plan\n";

    struct Entry {
        name: String,
        globs: Vec<String>,
    }

    struct Settings {
        vault: careerbrew_vault::transfer::Context,
        pairs: Pairs,
        defaults: Option<Canon>,
    }

    fn settings(ctx: &Ctx, vault: careerbrew_vault::transfer::Context) -> Option<Settings> {
        let pairs = editable_settings(&ctx.root, &vault.store())?;
        let defaults = ctx.team_layers()?.remove(KEY).map(|(value, _)| value);
        Some(Settings {
            vault,
            pairs,
            defaults,
        })
    }

    /// One `name=glob|glob` text as `project_priority.entries()` reads it.
    fn entry_of(text: &str) -> Entry {
        let (name, pats) = text.split_once('=').unwrap_or((text, ""));
        let mut globs: Vec<String> = pats
            .split('|')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect();
        if globs.is_empty() {
            globs.push(name.to_owned());
        }
        Entry {
            name: name.to_owned(),
            globs,
        }
    }

    fn pattern_text(text: &str) -> bool {
        plain(text) || (super::super::unowned::utf8_stdout() && text.chars().all(is_printable))
    }

    /// `project_priority.entries()`, rank order.
    fn entries(raw: Option<&Canon>) -> Option<Vec<Entry>> {
        let letters;
        let raw = match raw {
            None | Some(Canon::Null) => return Some(Vec::new()),
            Some(Canon::Str(text)) => {
                letters = text
                    .chars()
                    .map(|c| Canon::Str(c.to_string()))
                    .collect::<Vec<_>>();
                &letters
            }
            Some(Canon::List(items)) => items,
            Some(_) => return None,
        };
        let mut out = Vec::new();
        for item in raw {
            let Canon::Str(text) = item else { return None };
            if !pattern_text(text) {
                return None;
            }
            out.push(entry_of(text));
        }
        Some(out)
    }

    /// `_text(e)`: the bare name when its only pattern is the name.
    fn entry_text(e: &Entry) -> String {
        if e.globs.len() == 1 && e.globs[0] == e.name {
            e.name.clone()
        } else {
            format!("{}={}", e.name, e.globs.join("|"))
        }
    }

    /// `[a-z0-9][a-z0-9-]{0,39}`, whole.
    fn good_name(name: &str) -> bool {
        let b = name.as_bytes();
        (1..=40).contains(&b.len())
            && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
            && b.iter()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
    }

    /// `config._priority(v)` for printable text: the stored list, or the
    /// `ValueError` text (None when its `repr` would need escapes).
    fn validate(v: &str) -> Option<Result<Vec<String>, String>> {
        let mut out: Vec<String> = Vec::new();
        for raw in v.split(',').map(|x| x.trim_matches(is_space)) {
            if raw.is_empty() {
                continue;
            }
            let (name, eq, pats) = match raw.split_once('=') {
                Some((name, pats)) => (
                    name.trim_matches(is_space),
                    true,
                    pats.trim_matches(is_space),
                ),
                None => (raw, false, ""),
            };
            let globs: Vec<&str> = pats
                .split('|')
                .map(|g| g.trim_matches(is_space))
                .filter(|g| !g.is_empty())
                .collect();
            if !good_name(name) {
                if name.contains(['\'', '"', '\\']) {
                    return None;
                }
                return Some(Err(format!(
                    "project '{name}': use lowercase letters, digits, and dashes (max 40), for example tools=*/repo-a|*/repo-b"
                )));
            }
            if out.iter().any(|x| x.split('=').next() == Some(name)) {
                return Some(Err(format!(
                    "project {name} is listed twice; each project has one rank"
                )));
            }
            if eq && globs.is_empty() {
                return Some(Err(format!(
                    "project {name}: no pattern after '=' (fix: {name}=PROJ-* or just {name})"
                )));
            }
            if globs
                .iter()
                .any(|g| g.contains(is_space) || g.contains('=') || g.chars().count() > 80)
            {
                return Some(Err(format!(
                    "project {name}: a pattern has no spaces or '=' and at most 80 characters"
                )));
            }
            out.push(if globs.is_empty() {
                name.to_owned()
            } else {
                format!("{name}={}", globs.join("|"))
            });
        }
        if out.len() > 20 {
            return Some(Err("at most 20 projects".into()));
        }
        Some(Ok(out))
    }

    fn summary(ctx: &Ctx, settings: &Settings, entries: &[Entry]) -> Option<Vec<(u64, u64)>> {
        use careerbrew_projects::project_priority::{day_result_counts, open_task_counts};
        if entries
            .iter()
            .flat_map(|entry| &entry.globs)
            .any(|glob| !pattern_text(glob))
        {
            return None;
        }
        let store = settings.vault.store();
        let mut linked = Map::new();
        for (name, row) in super::super::rust24::load_projects(&store, &ctx.root)? {
            let Canon::Map(fields) = row else { return None };
            if let Some(tasks) = get(&fields, "tasks") {
                let Canon::List(tasks) = tasks else {
                    return None;
                };
                for task in tasks {
                    let Canon::Str(task) = task else { return None };
                    linked
                        .entry(task.clone())
                        .or_insert_with(|| Json::String(name.clone()));
                }
            }
        }
        let tasks = super::load(ctx)?
            .tasks
            .into_iter()
            .map(|task| from_canon(&Canon::Map(task)))
            .collect::<Vec<_>>();
        if tasks
            .iter()
            .any(|task| !task["title"].is_null() && !task["title"].is_string())
        {
            return None;
        }
        let ranked: Vec<_> = entries
            .iter()
            .map(|entry| json!({"name":entry.name, "match":entry.globs}))
            .collect();
        if !careerbrew_projects::project_priority::patterns_supported(&ranked) {
            return None;
        }
        let clock = work::clock(&settings.pairs)?;
        let today = careerbrew_career::when::strftime(&clock.at, "%Y-%m-%d");
        let day = ctx.root.join("day");
        let rows = store
            .read_jsonl(&day.join(format!("{today}.jsonl")), false)
            .ok()?;
        let results: Vec<_> = rows.iter().map(from_canon).collect();
        if results.iter().any(|row| {
            !row.is_object()
                || ["id", "title"]
                    .iter()
                    .any(|key| row.get(key).is_some_and(|value| !value.is_string()))
        }) {
            return None;
        }
        let urls = store
            .read_jsonl(&ctx.root.join("work/evidence.jsonl"), false)
            .ok()
            .map(|rows| {
                // A row without an id has no link to give; the others keep theirs.
                rows.iter()
                    .filter_map(|row| {
                        let row = from_canon(row);
                        let id = row["id"].as_str()?.to_owned();
                        let url = row["url"]
                            .as_str()
                            .map_or(Json::String(String::new()), |url| {
                                Json::String(url.to_owned())
                            });
                        Some((id, url))
                    })
                    .collect::<Map<_, _>>()
            })
            .unwrap_or_default();
        let open = open_task_counts(&tasks, &linked, &ranked);
        let today = day_result_counts(&results, &urls, &ranked);
        let counts = entries
            .iter()
            .map(|entry| {
                Some((
                    open.get(&entry.name)?.as_u64()?,
                    today.get(&entry.name)?.as_u64()?,
                ))
            })
            .collect();
        std::fs::create_dir_all(ctx.root.join("work")).ok()?;
        std::fs::create_dir_all(day).ok()?;
        counts
    }

    /// The line `show` adds when a row of the evidence gives no link.
    fn evidence_note(ctx: &Ctx, store: &careerbrew_vault::store::Store) -> Option<String> {
        let file = "work/evidence.jsonl";
        let fix = format!("correct it with careerbrew data edit {file}");
        let message = match store.read_jsonl(&ctx.root.join(file), false) {
            Ok(rows) => {
                let item = rows
                    .iter()
                    .position(|row| from_canon(row)["id"].as_str().is_none())?;
                careerbrew_vault::damaged::message(
                    file,
                    &format!("item {}", item + 1),
                    "has no id, so its link is not used",
                    &fix,
                )
            }
            Err(_) => careerbrew_vault::damaged::file_message(
                file,
                "cannot be read, so no link is used",
                &fix,
            ),
        };
        Some(message.trim_start_matches("error: ").to_owned())
    }

    fn summary_text(entries: &[Entry], counts: &[(u64, u64)]) -> String {
        if entries.is_empty() {
            return "no project priority yet: careerbrew work priority set <project> --match '<glob>' (globs match repos like */agentbrew, ticket keys like PROJ-*, or titles like *invoice*)\n".into();
        }
        let mut out = String::from(
            "project priority, rank 1 first (the PM update, the plan, and Next step follow it):\n",
        );
        for (i, (entry, (open, today))) in entries.iter().zip(counts).enumerate() {
            let task_suffix = if *open == 1 { "" } else { "s" };
            let item_suffix = if *today == 1 { "" } else { "s" };
            out.push_str(&format!(
                "  {}. {:<16} {:<32} {open} open task{task_suffix}, {today} item{item_suffix} today\n",
                i + 1, entry.name, entry.globs.join(", "),
            ));
        }
        out.push_str("change it: careerbrew work priority set <project> --rank <n> [--match <glob> ...], or careerbrew work priority remove <project>\n");
        out
    }

    /// `cli.main` on a caught `ValueError`.
    fn value_error(ctx: &Ctx, message: &str) -> Option<Outcome> {
        work::emit(
            ctx,
            "cli.error",
            &[
                ("command", quote("work.priority")),
                ("error", quote("valueerror")),
                ("via", quote(ctx.env.caps.via)),
            ],
        );
        Some(Outcome {
            stdout: format!("error: {message}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        })
    }

    fn write(ctx: &Ctx, settings: &Settings, list: Option<&[String]>) -> Option<()> {
        let value = list.map(|items| Canon::List(items.iter().cloned().map(Canon::Str).collect()));
        edit_setting(
            &ctx.root,
            &settings.vault.store(),
            &settings.pairs,
            KEY,
            value,
        )
    }

    pub(super) fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let vault = work::vault()?;
        if matches!(name, "work.priority.set" | "work.priority.remove") {
            if let Err(message) =
                careerbrew_vault::settings::rewrite_preflight(&ctx.root, &vault.store())?
            {
                return Some(super::super::rust05::settings_refusal(message));
            }
        }
        let settings = settings(ctx, vault.clone())?;
        let es = entries(get(&settings.pairs, KEY).or(settings.defaults.as_ref()))?;
        match name {
            "work.priority.show" => {
                let counts = summary(ctx, &settings, &es)?;
                let mut said = summary_text(&es, &counts);
                if let Some(note) = evidence_note(ctx, &vault.store()) {
                    said.push_str(&note);
                    said.push('\n');
                }
                served(said, 0)
            }
            "work.priority.set" => set(args, ctx, &settings, es),
            "work.priority.remove" => remove(args, ctx, &settings, es),
            _ => None,
        }
    }

    fn set(args: &Parsed, ctx: &Ctx, settings: &Settings, es: Vec<Entry>) -> Option<Outcome> {
        let project = args.text("project")?;
        let globs = args.list("match");
        if !plain(project) || globs.iter().any(|g| !pattern_text(g)) {
            return None;
        }
        let rank = match args.get("rank") {
            Value::Missing => None,
            Value::Int(n) => Some(*n),
            _ => return None,
        };
        if rank.is_some_and(|r| r < 1) {
            return value_error(ctx, "rank starts at 1 (the top project)");
        }
        let cur = es.iter().position(|e| e.name == project);
        let new = Entry {
            name: project.to_owned(),
            globs: if !globs.is_empty() {
                globs.to_vec()
            } else if let Some(at) = cur {
                es[at].globs.clone()
            } else {
                vec![project.to_owned()]
            },
        };
        let mut others: Vec<Entry> = es.into_iter().filter(|e| e.name != project).collect();
        let pos = match (rank, cur) {
            (Some(r), _) => usize::try_from(r - 1).ok()?,
            (None, Some(at)) => at,
            (None, None) => others.len(),
        }
        .min(others.len());
        others.insert(pos, new);
        let count = others.len();
        let joined = others.iter().map(entry_text).collect::<Vec<_>>().join(", ");
        let list = match validate(&joined)? {
            Ok(list) => list,
            Err(message) => return value_error(ctx, &format!("{KEY}: {message}")),
        };
        let after: Vec<Entry> = list.iter().map(|text| entry_of(text)).collect();
        let counts = summary(ctx, settings, &after)?;
        write(ctx, settings, Some(&list))?;
        work::emit(ctx, "config.set", &[("status", quote("ok"))]);
        work::emit(
            ctx,
            "work.priority",
            &[
                ("action", quote("set")),
                ("projects", count.to_string()),
                ("status", quote("ok")),
            ],
        );
        served(format!("{SAVED}{}", summary_text(&after, &counts)), 0)
    }

    fn remove(args: &Parsed, ctx: &Ctx, settings: &Settings, es: Vec<Entry>) -> Option<Outcome> {
        let project = args.text("project")?;
        if !plain(project) {
            return None;
        }
        if !es.iter().any(|e| e.name == project) {
            let names = es
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let have = if names.is_empty() { "none yet" } else { &names };
            return value_error(
                ctx,
                &format!("unknown project {project} in {KEY} (have: {have})"),
            );
        }
        let rest: Vec<Entry> = es.into_iter().filter(|e| e.name != project).collect();
        let count = rest.len();
        let list = if rest.is_empty() {
            None
        } else {
            let joined = rest.iter().map(entry_text).collect::<Vec<_>>().join(", ");
            match validate(&joined)? {
                Ok(list) => Some(list),
                Err(message) => return value_error(ctx, &format!("{KEY}: {message}")),
            }
        };
        let after = if let Some(list) = &list {
            list.iter().map(|text| entry_of(text)).collect()
        } else {
            entries(settings.defaults.as_ref())?
        };
        let counts = summary(ctx, settings, &after)?;
        write(ctx, settings, list.as_deref())?;
        if list.is_some() {
            work::emit(ctx, "config.set", &[("status", quote("ok"))]);
        }
        work::emit(
            ctx,
            "work.priority",
            &[
                ("action", quote("remove")),
                ("projects", count.to_string()),
                ("status", quote("ok")),
            ],
        );
        served(format!("{SAVED}{}", summary_text(&after, &counts)), 0)
    }
}

/// `work feed pull` and `work review-ask` where Python never reaches the
/// network. With no base or plugin evidence files and no entries in the
/// owner's source and connector lists, `evidence.sources_list()` is empty.
/// - `work feed pull` prints its "no feed connectors" line after one
///   `work.feed.pull` row with zero counts.
/// - `work review-ask URL` (no `--check`) stops at `parse_url` or at
///   `_connector` ("no github connector"), exit 2.
mod no_sources {
    use super::work::{self, plain, quote, served};
    use super::Ctx;
    use crate::args::{Parsed, Value};
    use crate::Outcome;
    use std::path::{Path, PathBuf};

    fn absent(path: &Path) -> Option<bool> {
        match std::fs::symlink_metadata(path) {
            Ok(_) => Some(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(true),
            Err(_) => None,
        }
    }

    // Copied from `rust07::repo_root` (private there).
    fn repo_root() -> Option<PathBuf> {
        match std::env::var("CAREERBREW_NATIVE_REPO") {
            Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
            Ok(_) => None,
            Err(_) => Some(careerbrew_vault::checkout::program()),
        }
    }

    /// With no evidence sources Python never consults a connector or a roster.
    fn nothing(ctx: &Ctx) -> Option<()> {
        if !ctx.root.is_absolute() || !absent(&repo_root()?.join("knowledge/evidence_sources"))? {
            return None;
        }
        if ctx.plugins_present() {
            use careerbrew_setup::redaction::{installed, plugin_resources};
            if !plugin_resources(&installed()?, "evidence_sources")?.is_empty() {
                return None;
            }
        }
        // A source in one of these needs its reader, so Python runs it.
        for (file, key) in [
            ("work/sources.yaml", "sources"),
            ("work/connectors.yaml", "connectors"),
        ] {
            let map = super::super::rust18::peek_map_yaml(&ctx.root.join(file))?;
            if !map
                .get(key)
                .is_none_or(|rows| rows.as_array().is_some_and(Vec::is_empty))
            {
                return None;
            }
        }
        Some(())
    }

    pub(super) fn feed_pull(ctx: &Ctx) -> Option<Outcome> {
        nothing(ctx)?;
        none_pulled(ctx)
    }

    /// Whether the repository ships no evidence sources of its own.
    pub(super) fn no_base_sources() -> Option<bool> {
        absent(&repo_root()?.join("knowledge/evidence_sources"))
    }

    /// `work feed pull` when no source has a feed reader.
    pub(super) fn none_pulled(ctx: &Ctx) -> Option<Outcome> {
        // A removed source takes its message with it (#3332).
        let note = careerbrew_feed::unread::clear(&ctx.root)
            .err()
            .map(|_| format!("  note: {}\n", careerbrew_feed::unread::NOT_SAVED));
        work::emit(
            ctx,
            "work.feed.pull",
            &[
                ("errors", "0".to_owned()),
                ("new", "0".to_owned()),
                ("sources", "0".to_owned()),
                ("status", quote("ok")),
            ],
        );
        let out = "no feed connectors: careerbrew connect slack | pagerduty | outlook, then careerbrew work feed pull\n";
        served(format!("{out}{}", note.unwrap_or_default()), 0)
    }

    /// `[\w.-]+` on ASCII text.
    fn word(text: &str) -> bool {
        !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    }

    /// `review_ask.PR_URL.match(url.strip())` on printable ASCII.
    fn is_pr_url(url: &str) -> bool {
        let url = url.trim_matches(' ');
        let Some(rest) = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
        else {
            return false;
        };
        let parts: Vec<&str> = rest.splitn(5, '/').collect();
        if parts.len() < 5 || parts[0].is_empty() || parts[3] != "pull" {
            return false;
        }
        if !word(parts[1]) || !word(parts[2]) {
            return false;
        }
        // `\d+` then anything (`match`, not `fullmatch`).
        parts[4].bytes().next().is_some_and(|b| b.is_ascii_digit())
    }

    pub(super) fn review_ask(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        if !matches!(args.get("check"), Value::Missing) {
            return None;
        }
        let url = args.text("url")?;
        if !plain(url) {
            return None;
        }
        let message = if is_pr_url(url) {
            // _connector checks policy before reading files or resolving a token.
            let policy = careerbrew_setup::plugins::effective_policy().ok()?;
            let allowed = policy.get("allowed_connectors")?;
            if !allowed.is_null() && !allowed.as_array()?.iter().any(|v| v == "github") {
                "github is not in the plugin policy allowed_connectors".to_owned()
            } else {
                nothing(ctx)?;
                "no github connector (fix: careerbrew connect github)".to_owned()
            }
        } else {
            let head =
                careerbrew_policy::outputs::cut(url, 80, &ctx.say_terms().unwrap_or_default());
            format!(
                "not a pull request link: {head} (fix: pass https://<host>/<owner>/<repo>/pull/<number>)"
            )
        };
        served(format!("error: {message} (breaks US-90)\n"), 2)
    }
}

/// A pull and a file import both ingest originals, track promises and
/// publish project notes. The live provider alone does not track promises.
pub(super) mod populated {
    use super::super::{rust14, rust18};
    use super::{cli_error, quote, served, work, Canon, Ctx, Outcome};
    use careerbrew_feed::{feed, sources, ComponentProvider, Declaration, Result};
    use careerbrew_live::live::Provider;
    use careerbrew_vault::atomic::StoreError;
    use serde_json::Value;
    use std::path::Path;

    pub(crate) struct Ingest<'a>(pub(crate) &'a Path);

    impl ComponentProvider for Ingest<'_> {
        fn declaration(&self, root: &Path) -> Result<Declaration> {
            Provider.declaration(root)
        }

        fn complete(&self, root: &Path, required: &[String], batch: &Value) -> Result<()> {
            Provider.complete(root, required, batch)
        }

        fn required_gaps(&self, root: &Path) -> Result<Vec<String>> {
            Provider.required_gaps(root)
        }

        fn track_fresh(&self, fresh: &[(Value, String)]) -> Result<()> {
            // A reply closes the ask in its thread. Like the promise
            // follow-up below, a failure here cannot retry ingest.
            if fresh.iter().any(|(row, _)| row["actor"] == "other") {
                let _ = feed::load(self.0)
                    .map(|rows| careerbrew_projects::asks::close_answered(self.0, &rows));
            }
            if !fresh
                .iter()
                .any(|(row, text)| row["actor"] == "me" && !text.is_empty())
            {
                return Ok(());
            }
            let result = feed::load(self.0).and_then(|rows| {
                let add =
                    |name: &str, title: &str, parent: &str, link: &str, kind: &str, promise| {
                        careerbrew_projects::projects::add_promise(
                            self.0, name, title, parent, link, kind, promise,
                        )
                    };
                Ok(careerbrew_projects::promises::track_with(
                    self.0,
                    &rows,
                    fresh,
                    Some(&careerbrew_memory::memory_sync::local_zone(self.0)),
                    &careerbrew_setup::redaction::terms_for_print(self.0)
                        .map_err(|why| careerbrew_projects::ProjectError::new("ValueError", why))?,
                    add,
                )?)
            });
            // Like promises.track_safely, a failed follow-up cannot retry ingest.
            for fields in
                careerbrew_projects::promises::log_rows(result.as_ref().map_err(|e| e.class))
            {
                careerbrew_feed::emit(self.0, "work.promise", fields)?;
            }
            Ok(())
        }
    }

    /// Check persisted inputs without creating a key or taking a lock.
    pub(crate) fn ready(ctx: &Ctx) -> Option<bool> {
        ready_with_plugins(ctx, false, false, true)
    }

    pub(crate) struct Import {
        pub allowed: bool,
        pub forget_personal: bool,
        pub publication_error: Option<(&'static str, String)>,
    }

    /// A terminal reports a failed open after saving events. With sync off, a
    /// failed promise lookup does not prevent the feed from saving events.
    pub(crate) fn ready_for_add(
        ctx: &Ctx,
        location: &str,
    ) -> Option<std::result::Result<Import, Outcome>> {
        let allowed = ready_with_plugins(ctx, false, false, false)?;
        let context = careerbrew_feed::context().ok()?;
        let mut import = Import {
            allowed,
            forget_personal: false,
            publication_error: None,
        };
        let failure = match careerbrew_projects::projects::read_document(
            &context.store(),
            &ctx.root,
            false,
        ) {
            Ok(Canon::Map(_)) => return Some(Ok(import)),
            Ok(value) if !careerbrew_day::inbox::truthy(&value) => return Some(Ok(import)),
            Ok(_) => None,
            Err(StoreError::Codec("yaml")) => return None,
            Err(error) => Some(error),
        };
        if !allowed {
            return Some(Ok(import));
        }
        // Unknown sync still blocks publication, but cannot authorize deletion.
        let sync = careerbrew_memory::memory_sync::enabled(&ctx.root).ok();
        if !sync.unwrap_or(true) {
            return Some(Ok(import));
        }
        import.forget_personal = sync == Some(true);
        let Some(failure) = failure else {
            let message = format!("work/projects.yaml{location}: expected a mapping (fix: replace the list or bare value with a projects mapping)");
            import.publication_error = Some(("attributeerror", message));
            return Some(Ok(import));
        };
        let (problem, fix) = match &failure {
            StoreError::Io(e) if e.kind() == std::io::ErrorKind::PermissionDenied => (
                "no permission to read it",
                "run chmod u+r work/projects.yaml in the data folder",
            ),
            StoreError::NoKey | StoreError::Vault => (
                "cannot open the sealed project record",
                "restore the file and its matching key from a backup",
            ),
            _ => (
                "cannot read the project file",
                "restore the file from a backup",
            ),
        };
        if ctx.terminal() && matches!(failure, StoreError::Io(_)) {
            import.publication_error = Some((
                "oserror",
                format!("work/projects.yaml: {problem} (fix: {fix})"),
            ));
            return Some(Ok(import));
        }
        Some(Err(closed_projects(problem, fix)))
    }

    fn closed_projects(problem: &str, fix: &str) -> Outcome {
        let message = careerbrew_vault::damaged::file_message("work/projects.yaml", problem, fix);
        Outcome {
            stdout: String::new(),
            stderr: format!("{message}\n"),
            code: 1,
            emit_event: false,
        }
    }

    /// As in normal publication, remove notes that have become personal.
    pub(crate) fn memory_stop(ctx: &Ctx) {
        let removed = careerbrew_memory::memory_sync::forget_personal(&ctx.root).unwrap_or(0);
        if removed > 0 {
            work::emit(
                ctx,
                "work.memory.forget",
                &[("dropped", removed.to_string()), ("status", quote("ok"))],
            );
        }
    }

    pub(crate) fn ready_for_live(ctx: &Ctx) -> Option<bool> {
        ready_with_plugins(ctx, true, false, true)
    }

    /// `source_rules`: the caller records a bad feed rules file for each
    /// source, as Python's `pull` does.
    fn ready_with_plugins(
        ctx: &Ctx,
        live_cycle: bool,
        source_rules: bool,
        needs_projects: bool,
    ) -> Option<bool> {
        let root = &ctx.root;
        let context = careerbrew_feed::context().ok()?;
        if context.root != *root || !rust14::context_ok(ctx) || !rust14::event_version_ok() {
            return None;
        }
        let settings = rust18::peek_map_yaml(&root.join("settings.yaml"))?;
        careerbrew_feed::feed::keep_cut(&serde_json::Value::Object(settings))?;
        if ctx.plugins_present() {
            if !root.join("plugins").is_dir()
                || (!live_cycle && ctx.team_layers()?.contains_key("project_priority"))
            {
                return None;
            }
            for (_, path) in careerbrew_live::live::plugin_files("team").ok()? {
                let roster = context
                    .store()
                    .read_yaml(&path, Canon::Map(Vec::new()), false)
                    .ok()?;
                let rows = match rust14::get(&roster, "team") {
                    None | Some(Canon::Null) => continue,
                    Some(Canon::List(rows)) => rows,
                    _ => return None,
                };
                if rows.iter().any(|row| {
                    rust14::string(row, "name").is_none()
                        || ["chat", "email", "login"].iter().any(|key| {
                            !matches!(
                                rust14::get(row, key),
                                None | Some(Canon::Null | Canon::Str(_))
                            )
                        })
                }) {
                    return None;
                }
            }
            let policy = careerbrew_setup::plugins::effective_policy().ok()?;
            if let Some(names) = policy
                .get("allowed_connectors")
                .filter(|names| !names.is_null())
            {
                for name in names.as_array()? {
                    if !name
                        .as_str()?
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
                    {
                        return None;
                    }
                }
            }
        }
        let store = context.store();
        let cycle = live_cycle && !source_rules;
        for path in [feed::events_path(root), feed::originals_path(root)] {
            let file = path.strip_prefix(root).ok()?.to_str()?;
            // An idle cycle reads no unchanged history (#3242).
            if cycle && careerbrew_live::live::history_unchanged(root, file) {
                continue;
            }
            let rows = match store.read_jsonl(&path, false) {
                Ok(rows) => rows,
                // The cycle names a file it cannot read. New rows stay out:
                // ingest reads both files before it writes.
                Err(_) if cycle => continue,
                Err(_) => return None,
            };
            for row in rows {
                rust14::string(&row, "id")?;
                rust14::string(&row, "at")?;
            }
        }
        for path in [feed::cycle_path(root), root.join("work/memory-sync.json")] {
            if !matches!(
                store.read_json(&path, Canon::Map(vec![]), false).ok()?,
                Canon::Map(_)
            ) {
                return None;
            }
        }
        rust14::read_yaml(root, "work/live-sources.yaml")?;
        // `team::load` and `feed::rules` read these as PyYAML does.
        for path in ["work/feed-rules.yaml", "work/team.yaml"] {
            let saved = store.read_bytes(&root.join(path), false).ok()?;
            if !saved.is_none_or(|bytes| {
                std::str::from_utf8(&bytes)
                    .is_ok_and(|text| careerbrew_vault::pyyaml_read::read(text).is_ok())
            }) {
                rust14::read_yaml(root, path)?;
            }
        }
        if needs_projects
            && !matches!(
                careerbrew_projects::projects::read_document(&context.store(), root, false).ok()?,
                Canon::Map(_) | Canon::Null
            )
        {
            return None;
        }
        match feed::rules(root) {
            Ok(_) => {}
            Err(error) if source_rules && error.class == "FeedError" => {}
            Err(_) => return None,
        }
        Provider.declaration(root).ok()?;
        ctx.business_visibility()
    }

    pub(crate) fn memory(ctx: &Ctx, allowed: bool, stdout: &mut String) -> bool {
        let Ok(stats) = careerbrew_memory::memory_sync::sync_out(&ctx.root, allowed) else {
            return false;
        };
        let count = |key: &str| stats[key].as_u64().unwrap_or_default();
        let (notes, projects, removed, errors) = (
            count("notes"),
            count("projects"),
            count("removed"),
            count("errors"),
        );
        if removed > 0 {
            work::emit(
                ctx,
                "work.memory.forget",
                &[("dropped", removed.to_string()), ("status", quote("ok"))],
            );
        }
        if notes > 0 || errors > 0 {
            work::emit(
                ctx,
                "work.memory.out",
                &[
                    ("errors", errors.to_string()),
                    ("notes", notes.to_string()),
                    ("projects", projects.to_string()),
                    ("status", quote(if errors == 0 { "ok" } else { "error" })),
                ],
            );
        }
        if notes > 0 {
            stdout.push_str(&format!(
                "project memory: {notes} note(s) written to {projects} project(s)\n"
            ));
        }
        if removed > 0 {
            stdout.push_str(&format!(
                "project memory: {removed} note(s) of events now personal removed\n"
            ));
        }
        true
    }

    /// The configured sources with a feed reader, in Python's order.
    fn feed_sources(ctx: &Ctx, turn: bool, unread: Option<&str>) -> Option<Vec<Value>> {
        let root = &ctx.root;
        let mut configs = Vec::new();
        for (file, key) in [
            ("work/sources.yaml", "sources"),
            ("work/connectors.yaml", "connectors"),
        ] {
            if unread == Some(file) {
                continue;
            }
            let map = rust18::peek_map_yaml(&root.join(file))?;
            // Python iterates an empty mapping as no rows (#2892).
            let empty = |rows: &&Value| rows.as_object().is_some_and(|map| map.is_empty());
            if let Some(rows) = map.get(key).filter(|rows| !empty(rows)) {
                for row in rows.as_array()? {
                    // The evidence step owns malformed kinds in a turn.
                    match row.get("kind").and_then(Value::as_str) {
                        None if !turn => return None,
                        Some("outlook")
                            if turn
                                && matches!(careerbrew_setup::value::to_canon(row), Canon::Map(fields) if careerbrew_day::loader::invalid_outlook(&fields)) =>
                        {
                            continue
                        }
                        Some("slack" | "pagerduty" | "outlook") => {
                            let mut cfg = row.clone();
                            cfg["origin"] = Value::from("user");
                            configs.push(cfg);
                        }
                        _ => (),
                    }
                }
            }
        }
        if ctx.plugins_present() {
            let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
            if vault.root != *root {
                return None;
            }
            let plugins = careerbrew_setup::redaction::installed()?;
            for (origin, row) in
                super::super::rust28b2_collect::plugin_sources(&vault.store(), &plugins)?
            {
                let kind = rust14::string(&row, "kind");
                if kind.is_none() && !turn {
                    return None;
                }
                if matches!(kind, Some("slack" | "pagerduty" | "outlook")) {
                    let mut row = careerbrew_setup::value::from_canon(&row);
                    row["origin"] = Value::from(origin);
                    configs.push(row);
                }
            }
        }
        if std::env::var_os("CAREERBREW_RUST13_SOURCE_FAILURE").is_some() {
            return None;
        }
        Some(configs)
    }

    /// The feed sources of a watcher turn, checked before its first write.
    /// The turn's own `memory` step matches the project priorities.
    pub(crate) fn turn_sources(ctx: &Ctx, unread: Option<&str>) -> Option<Vec<Value>> {
        let configs = feed_sources(ctx, true, unread)?;
        if !configs.is_empty() {
            // Each reader reports its own field errors. Transport is shared.
            if careerbrew_sources::transport::Transport::from_env().requires_proxy_handoff() {
                return None;
            }
            ready_with_plugins(ctx, true, true, true)?;
        }
        Some(configs)
    }

    /// `feed.pull()` of a watcher turn. A source that fails is one source
    /// error; Err names the class that stops the whole step.
    pub(crate) fn pull_turn(
        root: &Path,
        configs: &[Value],
        partial: Option<careerbrew_feed::unread::MissingList>,
    ) -> std::result::Result<Option<String>, &'static str> {
        sources::pull_with_page_note(root, configs, &Ingest(root), partial)
            .map(|(_, note)| note)
            .map_err(|error| error.class)
    }

    pub(super) fn pull(ctx: &Ctx) -> Option<Outcome> {
        let root = &ctx.root;
        let configs = feed_sources(ctx, false, None)?;
        // Python reads only the kinds with a feed reader: a git or a command
        // source beside them does not matter (#1995).
        if configs.is_empty() {
            if !super::no_sources::no_base_sources()? {
                return None;
            }
            return super::no_sources::none_pulled(ctx);
        }
        for cfg in &configs {
            sources::validate_fields(cfg).ok()?;
        }
        if careerbrew_sources::transport::Transport::from_env().requires_proxy_handoff() {
            return None;
        }
        let allowed = ready_with_plugins(ctx, false, true, true)?;
        let stats = match sources::pull_configured(root, &configs, &Ingest(root)) {
            Ok(stats) => stats,
            Err(e) => {
                return cli_error(ctx, "work.feed", &e.class.to_ascii_lowercase(), &e.message)
            }
        };
        let mut out = format!(
            "pulled {} source(s): {} new, {} updated, {} error(s)\n",
            stats["sources"], stats["new"], stats["updated"], stats["errors"]
        );
        if let Some(reasons) = stats["reasons"].as_array() {
            for reason in reasons.iter().filter_map(Value::as_str) {
                out.push_str(&format!("  {reason}\n"));
            }
        }
        for note in stats["notes"].as_array().into_iter().flatten() {
            if let Some(note) = note.as_str() {
                out.push_str(&format!("  note: {note}\n"));
            }
        }
        if !memory(ctx, allowed, &mut out) {
            return cli_error(
                ctx,
                "work.feed",
                "oserror",
                "could not update project memory",
            );
        }
        served(out, i32::from(stats["errors"] != 0))
    }
}
