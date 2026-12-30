//! Native CLI handlers owned by `rust-24` (see `steps/mod.rs`): the small,
//! certain cases of `time baseline`, `checklist` and `work project`.
//!
//! Python's `cmd_time`, `cmd_checklist` and `cmd_work_project`
//! (`src/careerbrew/cli.py`) and `work/projects.py` are the reference. Each
//! handler serves only these cases:
//! - `time baseline <action> <minutes>`: `config.set_value` through the
//!   rust-02 settings rows, as `config set` does (`rust05`), with its
//!   `ValueError` line;
//! - `checklist`: the native `/api/checklist` view (rust-29d,
//!   `careerbrew_web::work_views`) gives every step's done mark, including
//!   the work tools, watcher, task, goal and inbox files, and this prints
//!   it; a shape that view leaves to Python refuses here too;
//! - `work project list` for populated text and JSON views, with plugin host
//!   limits and agent readers;
//! - `work project rules`: owner output, hidden rules (exit 3), and unknown
//!   projects;
//! - confirmation for `rules-set` and `remove`, plus saving or clearing rules;
//! - confirmed removal of a project, including the parent and link guard;
//! - the `ProjectError` lines a writer raises before it changes anything
//!   (an unknown project, a project that is not a prep project, a bad kind
//!   or label), after taking the same `work/.projects.yaml.lock` Python's
//!   `@_writes` takes;
//! - `work project update` with a printable label and a list or no history.
//!   The project lock protects the read and the write of the newest 20 rows.
//! - `work project source <name> <kind> <ref>` with a known kind: the add
//!   (`rust28absorb::source`, #452) with its canonical ref and errors,
//!   plus exact removal and one undo per project (#424);
//! - `work project check --since --status`, and `work project prd --slot`
//!   out of range (Python's `SystemExit`), PRD outlines with at most one
//!   unchecked source and checks of ASCII requirements documents;
//! - wave 4 writers in plaintext and encrypted homes, saved with
//!   `pyyaml::safe_dump` under the project lock: `next` (`link_task`),
//!   `reference` for a saved ref or a known alias, `memory` (and `add --memory`)
//!   for an empty path, a file path, or an absolute folder, which gets the
//!   project's research log (never a `MEMORY.md` index), and `set` with only
//!   `--title` and `--group` when the project graph has no problem; each
//!   one's `ProjectError` lines too;
//! - `work project explain`: the outline of a project with no source, the
//!   unknown-project error, and `--check` of a file under any path whose
//!   text reads the same in Python;
//! - wave 6: `metrics time-saved` (text and `--json`) when every event row
//!   and baseline setting it reads has a shape Python reads the same way; it
//!   writes `out/time-saved.json` (a plaintext-by-design folder) only when
//!   the text changed, as `store.write_json_if_changed` does;
//! - wave 6: `cards publish --dry-run`, and the `PublishError` lines of a
//!   card that fails the bar (exit 1). Both write nothing but the `tutor/`
//!   folder Python's `paths.sub` makes. A publish that would write the
//!   public deck goes to Python: it dumps YAML at width 100, which
//!   `pyyaml::safe_dump` does not port.
//!
//! - outside ASCII (with UTF-8 output): file paths, the data folder path,
//!   and an invalid name in `add` and `show`, which gets Python's error.
//!   A `source` with no kind or reference gets its error line too;
//! - wave 7: the `ProjectError` lines of `work project add` (a new record
//!   holds a random id, so a successful add goes to Python); `work project
//!   show` of a project whose sources have no
//!   link (`://`) and whose ages are whole tenths of a day; `work project
//!   sync` when no project has sources or a memory file; `drill progress`
//!   with a base bank and a complete practice history, or before practice.
//! - wave 8: `signals` (text and `--json`), with sources and effects on a
//!   terminal with no plugin and hidden where stdout is no terminal and
//!   plugin policy keeps them so (#1420). The vault handles
//!   `signals reset` for an inbox key or a PM label.
//!
//! - wave 9: `telemetry status`, with the key from `CAREERBREW_POSTHOG_KEY` or
//!   the Keychain (a random install id is saved when none is), when no
//!   endpoint override is set and nothing can be pending (no yes time, or
//!   a key and no event log). `telemetry on` records new consent at the current UTC
//!   time and skips complete log lines through the settings event. It
//!   refuses before writing if an install event would leave.
//! - wave 9: `indie review --json` when no bet is active (so no `git`
//!   runs) and the day rows have the shape Python reads; the text form
//!   writes a run page and goes to Python.
//!
//! Each `say` text is redacted as Python does it (`Said`); the terms are
//! read before any write. `cards publish` checks public rows against the
//! profile and other terms before printing its verdict.
//!
//! Every other form refuses (exit 64, Python runs it) before any write:
//! redaction terms that cannot be read, a plugin reader this port cannot use, a `say` text
//! whose lines are not known and redact differently as one piece, any read
//! error, a write of project data, any text that is not printable ASCII, a
//! clock or zone Python could read differently, and anything a terminal
//! would show differently.
//!
//! The settings helpers (`settings_op` to `written_yaml`) are private copies
//! of the ones in `rust05.rs`, which keeps them private.
use super::rust05::{edit_setting_checked, editable_settings, set_plan, SetPlan};
use super::{Ctx, Said};
use crate::args::{Parsed, Value};
use crate::handover::blame;
use crate::{events, Outcome};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use careerbrew_web::json::J;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust24.rs`.
pub const COMMANDS: &[&str] = &[
    "work.project.deactivate",
    "work.project.activate",
    "time.baseline",
    "checklist",
    "work.project.list",
    "work.project.rules",
    "work.project.rules-set",
    "work.project.remove",
    "work.project.archive",
    "work.project.unarchive",
    "work.project.quiz",
    "work.project.gate",
    "work.project.update",
    "work.project.source",
    "work.project.check",
    "work.project.prd",
    "work.project.next",
    "work.project.reference",
    "work.project.memory",
    "work.project.set",
    "work.project.explain",
    "metrics.time-saved",
    "cards.publish",
    "work.project.add",
    "work.project.show",
    "work.project.sync",
    "drill.progress",
    "signals",
    "telemetry.status",
    "telemetry.on",
    "indie.review",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-24",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !ctx.root.is_absolute() || (name == "drill.progress" && ctx.team_defaults_present()) {
        return None;
    }
    // installed() can create a missing plugin folder when reading terms.
    if name == "work.project.list" && ctx.plugins_present() && !ctx.root.join("plugins").is_dir() {
        return None;
    }
    if matches!(name, "telemetry.status" | "telemetry.on") {
        if let Some(out) = super::rust02::company_command(name, false, false, ctx) {
            return Some(out);
        }
    }
    let terms = ctx.say_terms()?;
    if matches!(name, "work.project.quiz" | "work.project.gate") {
        return project_prep(name, args, ctx, &terms);
    }
    let out = if name == "cards.publish" {
        cards_publish(args, ctx)?
    } else {
        serve(name, args, ctx, &terms)?
    };
    let json = args.flag("json");
    let how = match name {
        // The `error:` line of `cli.main`, or one refusal line.
        _ if out.code == 2 => Said::One,
        // A saved link can span lines. project_since redacts whole rows.
        "work.project.check" if args.flag("since") => return Some(out),
        "signals" if json => return Some(out),
        // Project values are already redacted. Metrics use a plain `print`.
        "metrics.time-saved" | "work.project.list" if json => return Some(out),
        // The JSON is a plain `print`; the text form redacts its own lines.
        "indie.review" => return Some(out),
        // One `say` per line after a write. Each text is one line: counts,
        // fixed words and printable names.
        "work.project.add"
        | "work.project.check"
        | "work.project.sync"
        | "work.project.source"
        | "metrics.time-saved"
        | "telemetry.on"
        | "telemetry.status" => Said::Lines,
        // One `say` per row over stored text, and no write: the guarded form.
        "work.project.show" | "checklist" => Said::Unknown,
        "work.project.list" | "signals" if !json && args.text("action") != Some("reset") => {
            Said::Unknown
        }
        // `--check` writes its event row first; each problem is one
        // printable line.
        "work.project.explain" | "work.project.prd"
            if args.text("check").is_some_and(|c| !c.is_empty()) =>
        {
            Said::Lines
        }
        // One `say` text: one line, a rules text, or a JSON text.
        _ => Said::One,
    };
    super::said(out, &terms, how)
}

fn serve(name: &str, args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // Serialize the initial read with imports and other updates. When no
    // lock exists, keep the preflight that refuses without creating one.
    let lock = ctx.root.join("work/.projects.yaml.lock");
    let _held = if (name == "work.project.update"
        || (name == "work.project.check" && !args.flag("since")))
        && lock.is_file()
        && !careerbrew_vault::lock::held_here(&lock)
    {
        if !super::record_state::usable(&ctx.root, &lock) {
            return None;
        }
        Some(careerbrew_vault::lock::hold_exact(&lock).ok()?)
    } else {
        None
    };
    match name {
        "work.project.deactivate"
        | "work.project.activate"
        | "work.project.archive"
        | "work.project.unarchive" => project_status(name, args, ctx),
        "time.baseline" => time_baseline(args, ctx),
        "checklist" => checklist(ctx),
        "work.project.list" => project_list(args, ctx, terms),
        "work.project.rules" => project_rules(args, ctx),
        "work.project.rules-set" => project_rules_set(args, ctx),
        "work.project.remove" => project_remove(args, ctx),
        "work.project.update" => project_update(args, ctx),
        "work.project.source" => project_source(args, ctx),
        "work.project.check" => project_check(args, ctx),
        "work.project.prd" => project_prd(args, ctx),
        "work.project.next" => project_next(args, ctx),
        "work.project.reference" => project_reference(args, ctx),
        "work.project.memory" => project_memory(args, ctx),
        "work.project.set" => project_set(args, ctx),
        "work.project.explain" => project_explain(args, ctx),
        "metrics.time-saved" => time_saved(args, ctx),
        "work.project.add" => project_add(args, ctx),
        "work.project.show" => project_show(args, ctx),
        "work.project.sync" => project_sync(ctx),
        "drill.progress" => drill_progress(ctx),
        "signals" => signals(args, ctx, terms),
        "telemetry.status" => telemetry_status(ctx),
        "telemetry.on" => telemetry_on(ctx),
        // The domain crates panic on a pinned clock they cannot parse.
        "indie.review" => {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| indie_review(args, ctx)))
                .ok()
                .flatten()
        }
        _ => None,
    }
}

// ---------- outcomes and event rows ----------

pub(super) fn said(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// Printable ASCII only: it prints the same under every locale, and
/// Python's `str.strip` and `len` read it as Rust does.
pub(super) fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
}

/// One line that Python and Rust read the same: no control character or line
/// separator. A letter outside ASCII also needs UTF-8 output.
pub(super) fn typed_line(text: &str) -> bool {
    printable(text) || (one_line(text) && super::unowned::utf8_stdout())
}

/// A name to look up, in any language. A tab or a line end copied with it
/// does not refuse.
pub(super) fn name_line(name: &str) -> bool {
    typed_line(&name.replace(['\t', '\r', '\n'], " "))
}

fn printable_name(args: &Parsed) -> Option<&str> {
    args.text("name")
        .filter(|name| !name.is_empty() && name_line(name))
}

/// The name for a command that answers an invalid one with an error.
fn typed_name(args: &Parsed) -> Option<&str> {
    args.text("name")
        .filter(|name| !name.is_empty() && typed_line(name))
}

/// Appends one row as `events.emit` writes it: `ts`, `v` and the id
/// fields, sorted by key, in `json.dumps` form.
pub(super) fn emit(ctx: &Ctx, event: &str, fields: &[(&str, &str)]) {
    let rendered: Vec<(&str, String)> = fields
        .iter()
        .map(|(key, value)| (*key, quoted(value)))
        .collect();
    emit_json(ctx, event, &rendered);
}

/// A string in `json.dumps` form.
pub(super) fn quoted(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

/// `emit` with values already in `json.dumps` form (an int field).
pub(super) fn emit_json(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut pairs: Vec<(&str, String)> = vec![
        ("event", quoted(event)),
        ("ts", quoted(&events::stamp(secs))),
        ("v", quoted(events::version())),
    ];
    pairs.extend(fields.iter().map(|(key, value)| (*key, value.clone())));
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let mut line = String::from("{");
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            line.push_str(", ");
        }
        crate::render::py_string(key, &mut line);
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

/// `cli.main` on a caught error: one `cli.error` row, `error: <message>`,
/// exit 2, and no `cli.run` row. `class` is the lowercase class name.
fn cli_error(ctx: &Ctx, command: &str, class: &str, message: &str) -> Option<Outcome> {
    if !one_line(message) || (!printable(message) && !super::unowned::utf8_stdout()) {
        return None;
    }
    emit(
        ctx,
        "cli.error",
        &[
            ("command", command),
            ("error", class),
            ("via", ctx.env.caps.via),
        ],
    );
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

pub(super) fn project_error(ctx: &Ctx, message: &str) -> Option<Outcome> {
    cli_error(ctx, "work.project", "projecterror", message)
}

// ---------- the vault and plain values ----------

/// The vault context from the environment, when it resolves the key path
/// as Python's `keyfile.key_path` does (copied from `rust05`).
pub(super) fn vault_context() -> Option<Context> {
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

pub(super) type Pairs = Vec<(Canon, Canon)>;

/// A map whose keys are distinct strings (PyYAML keeps the last of a
/// repeated key; such a file goes to Python).
pub(super) fn plain_map(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(pairs)
            if pairs.iter().enumerate().all(|(i, (key, _))| {
                matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
            }) =>
        {
            Some(pairs)
        }
        _ => None,
    }
}

pub(super) fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// True when nothing (not even a dangling link) is at `path`.
pub(super) fn absent(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err()
}

/// `store.read_yaml(path, {}) or {}` as a map of distinct string keys;
/// None on a read error or another shape.
pub(super) fn read_map(store: &Store, path: &Path) -> Option<Pairs> {
    if absent(path) {
        return Some(Vec::new());
    }
    match store.read_yaml(path, Canon::Map(Vec::new()), false).ok()? {
        value @ Canon::Map(_) => plain_map(&value).cloned(),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

pub(super) fn project_map(store: &Store, root: &Path) -> Option<Pairs> {
    match careerbrew_projects::projects::read_document(store, root, false).ok()? {
        value @ Canon::Map(_) => plain_map(&value).cloned(),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

/// `paths.sub(...)`: Python makes the parent folders. None when a part
/// exists as anything but a folder.
pub(super) fn make_dirs(root: &Path, parts: &[&str]) -> Option<()> {
    let mut at: PathBuf = root.to_path_buf();
    for part in parts {
        at = at.join(part);
        if let Ok(meta) = std::fs::symlink_metadata(&at) {
            if !meta.is_dir() {
                return None;
            }
        }
    }
    std::fs::create_dir_all(&at).ok()
}

// ---------- the clock Python reads first ----------

fn digits(text: &str, lo: u32, hi: u32) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
        && text.parse::<u32>().is_ok_and(|n| (lo..=hi).contains(&n))
}

/// A `CAREERBREW_NOW` that `datetime.fromisoformat` reads for sure:
/// `YYYY-MM-DDTHH:MM:SS[+HH:MM]` on a day of the calendar. The shared clock
/// has added the seconds to a pin to the minute.
fn simple_now(text: &str) -> bool {
    if !text.is_ascii() {
        return false;
    }
    let (stamp, zone) = match text.get(19..) {
        Some(rest) if !rest.is_empty() => (&text[..19], Some(rest)),
        _ => (text, None),
    };
    let zone_ok = zone.is_none_or(|zone| {
        let b = zone.as_bytes();
        b.len() == 6
            && (b[0] == b'+' || b[0] == b'-')
            && digits(&zone[1..3], 0, 23)
            && b[3] == b':'
            && digits(&zone[4..6], 0, 59)
    });
    let b = stamp.as_bytes();
    let long = b.len() == 19 && b[16] == b':' && digits(&stamp[17..19], 0, 59);
    zone_ok
        && long
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && digits(&stamp[..4], 1, 9999)
        && digits(&stamp[5..7], 1, 12)
        && digits(&stamp[8..10], 1, 31)
        && civil_days(
            stamp[..4].parse().unwrap_or(0),
            stamp[5..7].parse().unwrap_or(0),
            stamp[8..10].parse().unwrap_or(0),
        )
        .is_some()
        && digits(&stamp[11..13], 0, 23)
        && digits(&stamp[14..16], 0, 59)
}

/// True when `calendar.now()` cannot raise: a pinned clock in a form
/// `fromisoformat` reads, and a `timezone` setting that is empty or names a
/// zone file `ZoneInfo` loads from the system zone folder.
pub(super) fn clock_safe(settings: &Pairs) -> bool {
    if let Ok(pinned) = careerbrew_vault::clock::read() {
        if !pinned.is_empty() && !simple_now(&pinned) {
            return false;
        }
    }
    zone_safe(settings)
}

/// Resolves a pin with no zone as `calendar.now()` does, for the components
/// that read only RFC 3339 (#1995). A pin with a zone, or none, stays.
pub(super) fn pin_zoneless_clock(root: &Path) -> Option<()> {
    let naive = careerbrew_vault::clock::text().is_some_and(|pin| {
        careerbrew_vault::clock::parse(&pin).is_ok_and(|(_, offset)| offset.is_none())
    });
    if naive {
        super::rust16::pin_clock(root)?;
    }
    Some(())
}

/// True when `calendar.local_tz()` cannot raise: a `timezone` setting that
/// is empty or names a zone file `ZoneInfo` loads from the system folder.
pub(super) fn zone_safe(settings: &Pairs) -> bool {
    match get(settings, "timezone") {
        Some(value) if truthy(value) => {
            let Canon::Str(zone) = value else {
                return false;
            };
            let ok_chars = zone
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c));
            ok_chars
                && !zone.starts_with('/')
                && !zone.split('/').any(|part| part.is_empty() || part == "..")
                && Path::new("/usr/share/zoneinfo").join(zone).is_file()
        }
        _ => true,
    }
}

// ---------- work project ----------

/// `projects._load()`: `(store.read_yaml(path(), {}) or {}).get("projects",
/// {}) or {}` as (name, record) pairs; None for any other shape or error.
pub(super) fn load_projects(store: &Store, root: &Path) -> Option<Vec<(String, Canon)>> {
    let top = project_map(store, root)?;
    project_pairs(&top)
}

pub(super) fn project_pairs(top: &Pairs) -> Option<Vec<(String, Canon)>> {
    let projects = match get(top, "projects") {
        None => return Some(Vec::new()),
        Some(value) if !truthy(value) => return Some(Vec::new()),
        Some(value) => plain_map(value)?,
    };
    projects
        .iter()
        .map(|(key, record)| match key {
            Canon::Str(key) => Some((key.clone(), record.clone())),
            _ => None,
        })
        .collect()
}

/// `projects._get`'s `ProjectError` text, or None when the project exists.
/// The names it lists must print the same: printable ASCII.
pub(super) fn unknown_text(every: &[(String, Canon)], name: &str) -> Option<Option<String>> {
    if every.iter().any(|(n, _)| n == name) {
        return Some(None);
    }
    let mut names: Vec<&str> = every.iter().map(|(n, _)| n.as_str()).collect();
    if !names.iter().all(|n| printable(n)) {
        return None;
    }
    names.sort_unstable();
    let have = if names.is_empty() {
        "none yet".to_owned()
    } else {
        names.join(", ")
    };
    // The answer is one line: a tab or a line end in the name is one space.
    let name = name.replace("\r\n", " ").replace(['\t', '\r', '\n'], " ");
    Some(Some(format!(
        "unknown project {name} (fix: `careerbrew work project add {name}`; have: {have})"
    )))
}

/// A writer's error for an unknown project; None (refuse) for a known one,
/// whose change only Python makes.
fn unknown(every: &[(String, Canon)], name: &str) -> Option<String> {
    unknown_text(every, name)?
}

/// Takes `work/.projects.yaml.lock` as `projects.locked()` does (making
/// `work/` first), and runs `f` under it.
pub(super) fn under_lock<T>(ctx: &Ctx, f: impl FnOnce() -> T) -> Option<T> {
    make_dirs(&ctx.root, &["work"])?;
    let lock = ctx.root.join("work").join(".projects.yaml.lock");
    if careerbrew_vault::lock::held_here(&lock) {
        return Some(f());
    }
    careerbrew_vault::lock::with_exact_lock(&lock, f).ok()
}

/// A `@_writes` writer that raises `ProjectError` after `_load()`: decide
/// from the records before any write, then again under the lock.
fn writer_error(
    ctx: &Ctx,
    decide: impl Fn(&[(String, Canon)]) -> Option<String>,
) -> Option<Outcome> {
    let vault = vault_context()?;
    let store = vault.store();
    if !(ctx.root.join("work").is_dir() || absent(&ctx.root.join("work"))) {
        return None;
    }
    decide(&load_projects(&store, &ctx.root)?)?;
    let again = under_lock(ctx, || {
        load_projects(&store, &ctx.root).and_then(|every| decide(&every))
    })??;
    project_error(ctx, &again)
}

/// A `@_writes` writer that raises `ProjectError` before `_load()`.
fn writer_early_error(ctx: &Ctx, message: &str) -> Option<Outcome> {
    if !printable(message) {
        return None;
    }
    under_lock(ctx, || ())?;
    project_error(ctx, message)
}

/// `projects.label`'s check of printable ASCII text: the stripped text, or
/// the error when it is longer than `limit`.
fn label(text: &str, what: &str, limit: usize) -> Option<Result<String, String>> {
    if !typed_line(text) {
        return None;
    }
    // `str.strip` and `len`: the same spaces, counted in characters.
    let value = text.trim();
    Some(if value.chars().count() > limit {
        Err(format!("{what} is one line of at most {limit} characters"))
    } else {
        Ok(value.to_owned())
    })
}

/// The Work page uses the full business view. Build the pipe response
/// from named fields only, so a new page field cannot enter it by default.
fn public_watch_row(row: &Canon) -> Option<Canon> {
    let fields = plain_map(row)?;
    let mut out = Vec::new();
    for key in [
        "name",
        "group",
        "parent",
        "archived",
        "status",
        "status_reason",
        "status_since",
        "quiet_until",
        "quiet",
        "stale_after_days",
        "stale",
        "last_checked_at",
    ] {
        let mut value = get(fields, key)?.clone();
        if key == "status_reason" && !matches!(&value, Canon::Str(reason) if reason == "archived") {
            value = Canon::Str(String::new());
        }
        put(&mut out, key, value);
    }
    let latest = match get(fields, "latest_update")? {
        Canon::Null => Canon::Null,
        update => {
            let mut saved = plain_map(update)?.clone();
            if saved.len() != 3
                || !["at", "kind", "text"]
                    .iter()
                    .all(|k| matches!(get(&saved, k), Some(Canon::Str(_))))
            {
                return None;
            }
            pop(&mut saved, "text");
            Canon::Map(saved)
        }
    };
    put(&mut out, "latest_update", latest);
    let Canon::List(sources) = get(fields, "sources")? else {
        return None;
    };
    let mut shown = Vec::new();
    for source in sources {
        let fields = plain_map(source)?;
        let mut saved = Vec::new();
        for key in ["kind", "ref", "checked_at", "stale", "reference", "reader"] {
            put(&mut saved, key, get(fields, key)?.clone());
        }
        shown.push(Canon::Map(saved));
    }
    put(&mut out, "sources", Canon::List(shown));
    for key in ["prep", "focus"] {
        if let Some(value) = get(fields, key) {
            put(&mut out, key, value.clone());
        }
    }
    Some(Canon::Map(out))
}

fn redact_strings(value: &mut Canon, terms: &[String]) {
    match value {
        Canon::Str(text) => *text = careerbrew_policy::outputs::redact(text, terms),
        Canon::List(items) => items
            .iter_mut()
            .for_each(|item| redact_strings(item, terms)),
        Canon::Map(fields) => fields
            .iter_mut()
            .for_each(|(_, item)| redact_strings(item, terms)),
        _ => {}
    }
}

fn populated_project_list(
    ctx: &Ctx,
    records: &Pairs,
    args: &Parsed,
    allowed_hosts: Option<Vec<String>>,
    business: bool,
    terms: &[String],
) -> Option<Outcome> {
    use careerbrew_projects::views::{Projects, Reading};
    if business && !super::unowned::utf8_stdout() {
        return None;
    }
    super::rust16::pin_clock(&ctx.root)?;
    let mut agent_reads = Vec::new();
    for plugin in careerbrew_setup::plugins::installed().ok()? {
        // installed() validates agent_reads as a list of connector names.
        agent_reads.extend(careerbrew_setup::value::strings(
            plugin.manifest.get("agent_reads"),
        ));
    }
    let reading = Reading {
        data_root: ctx.root.clone(),
        home: std::env::var_os("HOME")?.into(),
        now: careerbrew_teacher::now_local(&ctx.root),
        agent_reads,
        allowed_hosts,
    };
    let projects = Projects::read(records, &reading)?;
    let scope = args
        .text("status")
        .unwrap_or(if args.flag("all") { "all" } else { "active" });
    if !args.flag("json") {
        return said(projects.list_text(&reading, scope, business)?, 0);
    }
    let mut displayed = Vec::new();
    for row in projects.watch_rows(&reading, scope != "active")? {
        let status = get(plain_map(&row)?, "status")?;
        if scope == "all" || matches!(status, Canon::Str(status) if status == scope) {
            displayed.push(if business {
                row
            } else {
                public_watch_row(&row)?
            });
        }
    }
    let mut rows = Canon::List(displayed);
    if !terms.is_empty() {
        redact_strings(&mut rows, terms);
    }
    let mut json = super::rust20::indented_json_with_finite_floats(&rows)?;
    json.push('\n');
    said(json, 0)
}

fn project_list(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // Use the same policy for field visibility and source classification.
    // The full business view includes titles, updates and source status.
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let business = ctx.terminal() || policy.get("agent_may_read_business")?.as_bool()?;
    if args.flag("active") && args.flag("all") {
        return None;
    }
    if args.text("status").is_some() && (args.flag("active") || args.flag("all")) {
        return None;
    }
    let vault = vault_context()?;
    let store = vault.store();
    let settings = read_map(&store, &ctx.root.join("settings.yaml"))?;
    if !clock_safe(&settings) {
        return None;
    }
    if !(ctx.root.join("work").is_dir() || absent(&ctx.root.join("work"))) {
        return None;
    }
    let top = project_map(&store, &ctx.root)?;
    if let Some(records) = get(&top, "projects").filter(|v| truthy(v)) {
        let hosts = policy.get("allowed_hosts")?;
        // Null permits every host. An empty list permits only loopback.
        let allowed_hosts = if hosts.is_null() {
            None
        } else {
            Some(
                hosts
                    .as_array()?
                    .iter()
                    .map(|host| host.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?,
            )
        };
        return populated_project_list(
            ctx,
            plain_map(records)?,
            args,
            allowed_hosts,
            business,
            terms,
        );
    }
    make_dirs(&ctx.root, &["work"])?;
    args.accept(&["active", "all"]); // There is no project to filter.
    if args.flag("json") {
        return said("[]\n".to_owned(), 0);
    }
    if args.text("status") == Some("inactive") {
        return said("no inactive projects\n".to_owned(), 0);
    }
    said(
        "no projects yet: careerbrew work project add <name>\n".to_owned(),
        0,
    )
}

fn project_rules(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let vault = vault_context()?;
    let store = vault.store();
    if !(ctx.root.join("work").is_dir() || absent(&ctx.root.join("work"))) {
        return None;
    }
    let every = load_projects(&store, &ctx.root)?;
    make_dirs(&ctx.root, &["work"])?;
    if let Some(message) = unknown_text(&every, name)? {
        return project_error(ctx, &message);
    }
    let record = plain_map(&every.iter().find(|(n, _)| n == name)?.1)?;
    let rules = match get(record, "standing_rules") {
        None => Some(""),
        Some(Canon::Str(text)) => Some(text.as_str()),
        Some(Canon::Null) => None,
        Some(_) => return None,
    };
    if rules.is_some_and(|text| !text.is_empty()) {
        if ctx.business_visibility()? {
            if !super::unowned::utf8_stdout() {
                return None;
            }
        } else {
            return said(
                "standing rules are business data; reading them requires a terminal, owner UI, or plugin read permission\n".to_owned(),
                3,
            );
        }
    }
    if args.flag("json") {
        let shown = rules.map_or_else(|| "null".to_owned(), quoted);
        return said(format!("{{\"rules\": {shown}}}\n"), 0);
    }
    let text = rules
        .filter(|text| !text.is_empty())
        .unwrap_or("no standing rules");
    said(format!("{text}\n"), 0)
}

fn project_rules_set(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // The required mutually exclusive `--text` / `--clear`: argparse
    // rejects none or both.
    let text = args.text("text");
    if text.is_some() == args.flag("clear") {
        return None;
    }
    let name = printable_name(args)?;
    if !args.flag("yes") {
        return said(
            "standing rules were not changed; rerun with --yes to confirm replacement\n".to_owned(),
            1,
        );
    }
    let text = text.unwrap_or("");
    // `set_rules` loads first, then evaluates `label(...)`, then `_get`.
    let labelled = label(text, "standing rules", 1000)?;
    project_write(ctx, |store| {
        let mut every = writer_projects(store, ctx)?;
        let value = match &labelled {
            Ok(value) => value,
            Err(message) => return Some(Change::Error(message.clone())),
        };
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        put(
            record_mut(&mut every, name)?,
            "standing_rules",
            Canon::Str(value.clone()),
        );
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: "standing rules saved\n".to_owned(),
            event: Some(vec![("action", quoted("rules")), ("status", quoted("ok"))]),
        })
    })
}

fn writer_projects(store: &Store, ctx: &Ctx) -> Option<Vec<(String, Canon)>> {
    let work = ctx.root.join("work");
    if work.is_symlink()
        || work.join("projects.yaml").is_symlink()
        || work.join(".projects.yaml.lock").is_symlink()
    {
        return None;
    }
    // PyYAML mutates an aliased list in every project that shares it.
    // Use the edit parser on the very bytes we plan to rewrite.
    let path = ctx.root.join("work/projects.yaml");
    let text = store.read_text(&path, Some(""), false).ok()??;
    let doc = careerbrew_vault::json_yaml::settings_for_edit(&text).ok()?;
    Some(if truthy(&doc) {
        project_pairs(plain_map(&doc)?)?
    } else {
        Vec::new()
    })
}

fn project_remove(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    if !args.flag("yes") {
        return said(
            format!("not removed: this deletes the record of {name} (its memory file and tasks stay); rerun with --yes to confirm, or keep it with: careerbrew work project archive {name}\n"),
            2,
        );
    }
    project_write(ctx, |store| {
        let mut every = writer_projects(store, ctx)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let index = every.iter().position(|(n, _)| n == name)?;
        let (_, target) = every.remove(index);
        let mut users = Vec::new();
        for (other, record) in &every {
            if parent_of(record)? == name || links_of(record)?.iter().any(|link| link == name) {
                users.push(other.as_str());
            }
        }
        if !users.is_empty() {
            users.sort_unstable();
            let names = users.join(", ");
            return Some(Change::Error(format!(
                "{names} name {name} as a parent or link (fix: `careerbrew work project set <name> --parent none --unlink {name}` first, or archive it)"
            )));
        }

        let mut out = format!("{name} removed");
        match get(plain_map(&target)?, "memory") {
            None => {}
            Some(value) if !truthy(value) => {}
            Some(Canon::Str(path)) if typed_line(path) => {
                out.push_str(&format!("; its memory file stays: {path}"))
            }
            _ => return None,
        }
        if project_ranked(ctx, store, name)? {
            out.push_str(&format!(
                " (it is still ranked: careerbrew work priority remove {name})"
            ));
        }
        out.push('\n');
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out,
            event: Some(vec![("action", quoted("remove")), ("status", quoted("ok"))]),
        })
    })
}

/// Read the priority reminder before committing the deletion. A pattern
/// after the first equals sign never forms part of the project name.
fn project_ranked(ctx: &Ctx, store: &Store, name: &str) -> Option<bool> {
    let settings = read_map(store, &ctx.root.join("settings.yaml"))?;
    match get(&settings, "project_priority") {
        None if ctx.team_defaults_present() => None,
        None => Some(false),
        Some(value) if !truthy(value) => Some(false),
        Some(Canon::List(entries)) => {
            let mut ranked = false;
            for entry in entries {
                let Canon::Str(text) = entry else {
                    return None;
                };
                ranked |= text.split('=').next() == Some(name);
            }
            Some(ranked)
        }
        _ => None,
    }
}

const UPDATE_KINDS: &[&str] = &["company", "project", "team", "other", "approval"];

fn project_update(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let kind = args.text("kind")?;
    let text = args.text("text")?;
    if !printable(kind) {
        return None;
    }
    if !UPDATE_KINDS.contains(&kind) {
        return writer_early_error(
            ctx,
            &format!(
                "unknown update kind {kind}; use one of {}",
                UPDATE_KINDS.join(", ")
            ),
        );
    }
    // Python refuses a second line with its own sentence.
    if text.trim().contains('\n') && text.split('\n').all(typed_line) {
        return writer_early_error(ctx, "an update is one line of at most 200 characters");
    }
    let value = match label(text, "an update", 200)? {
        Err(message) => return writer_early_error(ctx, &message),
        Ok(value) if value.is_empty() => {
            return writer_early_error(ctx, "an update needs one line of text");
        }
        Ok(value) => value,
    };
    // Validate explicit clocks before creating a lock file. With no pin,
    // pin_clock would freeze the wall time while this writer waits.
    if careerbrew_vault::clock::read() != Err(std::env::VarError::NotPresent) {
        super::rust16::pin_clock(&ctx.root)?;
    } else {
        super::rust16::zone_settings(&ctx.root)?;
    }
    let vault = vault_context()?;
    let store = vault.store();
    let mut every = load_projects(&store, &ctx.root)?;
    if unknown_text(&every, name)?.is_some() {
        return writer_error(ctx, |every| unknown(every, name));
    }
    // projects.UPDATES_KEPT includes the new row.
    const KEPT: usize = 20;
    let mut updates = match get(record_mut(&mut every, name)?, "updates") {
        None | Some(Canon::Null) => Vec::new(),
        Some(Canon::List(rows)) => rows[rows.len().saturating_sub(KEPT - 1)..].to_vec(),
        _ => return None,
    };
    save_yaml(&every)?;
    store.prepare_write_key().ok()?;
    let (stamp, saved) = under_lock(ctx, || {
        if load_projects(&store, &ctx.root)? != every {
            return None;
        }
        let stamp = careerbrew_teacher::now_local(&ctx.root)
            .to_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        updates.push(Canon::Map(vec![
            (Canon::Str("at".into()), Canon::Str(stamp.clone())),
            (Canon::Str("kind".into()), Canon::Str(kind.into())),
            (Canon::Str("text".into()), Canon::Str(value)),
        ]));
        put(
            record_mut(&mut every, name)?,
            "updates",
            Canon::List(updates),
        );
        let file = ctx.root.join("work/projects.yaml");
        Some((stamp, save_confirmed(&store, &file, &save_yaml(&every)?)))
    })??;
    match saved {
        Saved::Yes => {}
        Saved::Denied => return denied(ctx),
        Saved::Unknown => return project_error(ctx, UNCONFIRMED),
    }
    emit(
        ctx,
        "work.project",
        &[("action", "update"), ("status", "ok")],
    );
    said(format!("{name}: {kind} update noted at {stamp} (latest change in the Work view and `work project list --json`)\n"), 0)
}

#[path = "rust24_crucial.rs"]
pub(super) mod crucial;

const SOURCE_KINDS: &[&str] = &["doc", "tracker", "repo", "chat", "memory", "url"];

fn project_source(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    if args.text("crucial").is_some() || args.text("changed_at").is_some() {
        return crucial::mark(args, ctx, name);
    }
    if let Some(reference) = args.text("remove") {
        if args.text("ref").is_some() {
            return project_error(ctx, "give only the saved ref after --remove");
        }
        // Both passes of project_write must see the same token.
        return edit_source(
            ctx,
            name,
            SourceEdit::Remove {
                reference,
                kind: args.text("kind"),
                token: random_install_id()?,
            },
        );
    }
    if let Some(token) = args.text("undo_remove") {
        if args.text("kind").is_some() || args.text("ref").is_some() {
            return project_error(
                ctx,
                "give only the project name and --undo-remove token to undo removal",
            );
        }
        return edit_source(ctx, name, SourceEdit::Restore(token));
    }
    let (Some(kind), Some(_)) = (args.text("kind"), args.text("ref")) else {
        return project_error(
            ctx,
            "give <kind> <ref> to add a source, or --remove <ref> to remove one",
        );
    };
    if !printable(kind) {
        return None;
    }
    if SOURCE_KINDS.contains(&kind) {
        return super::rust28absorb::source(args, ctx);
    }
    writer_early_error(
        ctx,
        &format!(
            "unknown source kind {kind}; use one of {}",
            SOURCE_KINDS.join(", ")
        ),
    )
}

enum SourceEdit<'a> {
    Remove {
        reference: &'a str,
        kind: Option<&'a str>,
        token: String,
    },
    Restore(&'a str),
}

fn edit_source(ctx: &Ctx, name: &str, edit: SourceEdit<'_>) -> Option<Outcome> {
    use super::rust28absorb::kind_ref;
    project_write(ctx, |store| {
        let mut every = writer_projects(store, ctx)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        let out = match &edit {
            SourceEdit::Remove {
                reference,
                kind,
                token,
            } => {
                let Canon::List(sources) = get_mut(record, "sources")? else {
                    return None;
                };
                let mut hits = Vec::new();
                for (index, source) in sources.iter().enumerate() {
                    let (saved_kind, saved_ref) = kind_ref(source)?;
                    if saved_ref == *reference && kind.is_none_or(|k| k == saved_kind) {
                        hits.push(index);
                    }
                }
                if hits.len() > 1 {
                    return Some(Change::Error("multiple sources share this ref; use work project source <name> <kind> --remove <ref>".into()));
                }
                let Some(index) = hits.pop() else {
                    return Some(Change::Error(
                        "no matching source; see work project show for the exact saved ref".into(),
                    ));
                };
                let source = sources.remove(index);
                put(
                    record,
                    "removed_source",
                    Canon::Map(vec![
                        (Canon::Str("token".into()), Canon::Str(token.clone())),
                        (Canon::Str("index".into()), Canon::Int(index.into())),
                        (Canon::Str("source".into()), source),
                    ]),
                );
                let quoted_name = careerbrew_voice::shlex::quote(name);
                format!("source removed from {name}\nundo: careerbrew work project source --undo-remove {token} -- {quoted_name}\n")
            }
            SourceEdit::Restore(token) => {
                let stale = || {
                    Some(Change::Error(
                        "this removal is no longer available to undo".into(),
                    ))
                };
                let Some(saved) = get(record, "removed_source").filter(|s| truthy(s)) else {
                    return stale();
                };
                let fields = plain_map(saved)?;
                let Canon::Str(saved_token) = get(fields, "token")? else {
                    return None;
                };
                if saved_token != *token {
                    return stale();
                }
                let Canon::Int(index) = get(fields, "index")? else {
                    return None;
                };
                let index = usize::try_from(index).ok()?;
                let source = get(fields, "source")?.clone();
                let key = kind_ref(&source)?;
                let Canon::List(sources) = get_mut(record, "sources")? else {
                    return None;
                };
                for other in sources.iter() {
                    if kind_ref(other)? == key {
                        return Some(Change::Error(
                            "this source has already been added again".into(),
                        ));
                    }
                }
                sources.insert(index.min(sources.len()), source);
                pop(record, "removed_source");
                format!("source restored to {name}\n")
            }
        };
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out,
            event: None,
        })
    })
}

/// Report only states determined by the saved record. A checked local
/// file needs a stat, and a terminal may need to call an external reader.
/// `secrets.resolve`, before any request: the plugin policy's
/// `secret_backends`, then env, keychain or op. Err is what Python records.
fn source_token(kind: &str, reference: &str) -> Result<String, String> {
    careerbrew_sources::transport::secret(reference).map_err(|error| read_error(kind, &error))
}

/// The reason `research.read` records for a failed read.
fn read_error(kind: &str, error: &careerbrew_sources::SourceError) -> String {
    if let Some(code) = error.http_error_status() {
        return format!("{kind} answered {code}");
    }
    let class = match error.class {
        "ConnectorError" | "SecretError" | "MissingSecretError" => return error.message.clone(),
        "ValueError" if error.message == "invalid JSON" => "JSONDecodeError",
        class => class,
    };
    format!("{kind} could not be read ({class})")
}

/// One request at a time, each with its own time limit.
struct Api {
    transport: careerbrew_sources::transport::Transport,
    address: String,
    allowed: Option<Vec<String>>,
    auth: String,
}

impl Api {
    /// None when only Python can send to this address.
    fn new(address: &str, auth: String) -> Option<Self> {
        let transport = careerbrew_sources::transport::Transport::from_env();
        requested(address)?;
        let allowed = careerbrew_sources::allowed_hosts().ok()?;
        Some(Self {
            transport,
            address: address.to_owned(),
            allowed,
            auth,
        })
    }

    /// The reason for a link `urllib` cannot send: the host policy is
    /// checked first, then `http.client` raises `class`.
    fn unsent(&self, kind: &str, class: &str) -> String {
        match careerbrew_sources::http::check_host(&self.address, self.allowed.as_deref()) {
            Ok(()) => format!("{kind} could not be read ({class})"),
            Err(error) => read_error(kind, &error),
        }
    }

    fn get(&self, kind: &str, url: &str) -> Result<serde_json::Value, String> {
        self.transport
            .within(std::time::Duration::from_secs(30))
            .get_json_as_urllib(
                url,
                &[
                    ("Content-Type", "application/json".to_owned()),
                    ("Authorization", self.auth.clone()),
                ],
                self.allowed.as_deref(),
            )
            .map_err(|error| read_error(kind, &error))
    }
}

/// The parts of the address `urllib` requests for this text. None when this
/// client cannot read it as Python does.
fn requested(address: &str) -> Option<careerbrew_sources::http::Url> {
    if careerbrew_sources::transport::Transport::from_env().urllib_needs_python(address) {
        return None;
    }
    let sent = careerbrew_sources::transport::urllib_url(address);
    careerbrew_sources::http::parse_url(&sent.clean).ok()
}

/// `connectors.http_get` of a saved web page, ready to send.
pub(super) struct PageTarget {
    transport: careerbrew_sources::transport::Transport,
    allowed: Option<Vec<String>>,
    url: String,
}

/// Everything a page read decides before its request. None when only Python
/// can read it.
pub(super) fn page_target(reference: &str) -> Option<Result<PageTarget, String>> {
    let transport = careerbrew_sources::transport::Transport::from_env();
    requested(reference)?;
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    let sent = careerbrew_sources::transport::urllib_url(reference);
    if let Err(error) = careerbrew_sources::http::check_host(&sent.clean, allowed.as_deref()) {
        return Some(Err(read_error("url", &error)));
    }
    Some(Ok(PageTarget {
        transport,
        allowed,
        url: reference.to_owned(),
    }))
}

impl PageTarget {
    /// The page as text: its tags cut out, as `research._read` cuts them.
    pub(super) fn send(&self) -> Result<String, String> {
        let bytes = self
            .transport
            .within(std::time::Duration::from_secs(30))
            .get_as_urllib(
                &self.url,
                &[(
                    "User-Agent",
                    "careerbrew/0.2 (personal job search)".to_owned(),
                )],
                self.allowed.as_deref(),
            )
            .map_err(|error| read_error("url", &error))?;
        Ok(careerbrew_sources::http::page_text(&String::from_utf8_lossy(&bytes))?.into_owned())
    }
}

/// A repository read, ready to send.
pub(super) struct RepoTarget {
    api: Api,
    url: String,
}

impl RepoTarget {
    pub(super) fn send(&self) -> Result<Vec<serde_json::Value>, String> {
        let pulls = self.api.get("repo", &self.url)?;
        pulls
            .as_array()
            .cloned()
            .ok_or_else(|| "repo could not be read (TypeError)".to_owned())
    }
}

/// Read pull requests from the configured GitHub connector.
pub(super) fn repo_pulls(
    vault: &Context,
    reference: &str,
) -> Option<Result<Vec<serde_json::Value>, String>> {
    Some(repo_target(vault, reference)?.and_then(|target| target.send()))
}

/// Everything [`repo_pulls`] decides before its request.
pub(super) fn repo_target(vault: &Context, reference: &str) -> Option<Result<RepoTarget, String>> {
    let valid_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    let (owner, repo) = reference.split_once('/')?;
    if !valid_part(owner) || !valid_part(repo) {
        return None;
    }
    repo_source_target(vault, reference)
}

/// [`repo_target`] for a reference the caller has checked.
pub(super) fn repo_source_target(
    vault: &Context,
    reference: &str,
) -> Option<Result<RepoTarget, String>> {
    if let Some(reason) = denied_connector("github")? {
        return Some(Err(reason));
    }
    let Some(config) = user_connector(vault, "github")? else {
        return Some(Err(no_connector("github")));
    };
    let api = config
        .get("api")
        .map_or(Some("https://api.github.com"), serde_json::Value::as_str)?;
    let api = api.trim_end_matches('/');
    let token = match source_token("repo", config.get("token")?.as_str()?) {
        Ok(token) => token,
        Err(reason) => return Some(Err(reason)),
    };
    let sender = Api::new(api, format!("Bearer {token}"))?;
    let url =
        format!("{api}/repos/{reference}/pulls?state=all&sort=updated&direction=desc&per_page=50");
    Some(Ok(RepoTarget { api: sender, url }))
}

/// One pull request or issue, as `research.read` sees it.
pub(super) struct GithubItem {
    pub(super) title: String,
    pub(super) notes: Vec<String>,
    pub(super) updated: String,
}

/// A pull request or issue read, ready to send.
pub(super) struct ItemTarget {
    api: Api,
    url: String,
    kind: String,
    number: String,
    reference: String,
}

pub(super) fn github_item_notes(
    vault: &Context,
    reference: &str,
    terms: &[String],
) -> Option<Result<GithubItem, String>> {
    Some(github_item_target(vault, reference)?.and_then(|target| target.send(terms)))
}

/// Everything [`github_item_notes`] decides before its request.
pub(super) fn github_item_target(
    vault: &Context,
    reference: &str,
) -> Option<Result<ItemTarget, String>> {
    let item = super::rust28absorb::refs::github_item(reference)??;
    let [owner, repo, kind, number] = item.as_slice() else {
        return None;
    };
    if [owner, repo].iter().any(|part| {
        part == &"."
            || part == &".."
            || !part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    }) {
        return None;
    }
    if let Some(reason) = denied_connector("github")? {
        return Some(Err(reason));
    }
    let Some(config) = user_connector(vault, "github")? else {
        return Some(Err(no_connector("github")));
    };
    let api = config
        .get("api")
        .map_or(Some("https://api.github.com"), serde_json::Value::as_str)?;
    let api = api.trim_end_matches('/');
    let target = requested(api)?;
    let original = requested(reference)?;
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    let sent = careerbrew_sources::transport::urllib_url(reference);
    careerbrew_sources::http::check_host(&sent.clean, allowed.as_deref()).ok()?;
    // Python makes both hosts small, letters outside ASCII too.
    let (item_host, api_host) = (original.host.to_lowercase(), target.host.to_lowercase());
    if api_host != item_host
        && (item_host.as_str(), api_host.as_str()) != ("github.com", "api.github.com")
    {
        return Some(Err(
            "the GitHub connector host does not match this item host".to_owned(),
        ));
    }
    let token = match source_token("url", config.get("token")?.as_str()?) {
        Ok(token) => token,
        Err(reason) => return Some(Err(reason)),
    };
    // Python names a host outside ASCII on the wire by its own rules.
    if !api_host.is_ascii() {
        return None;
    }
    let sender = Api::new(api, format!("Bearer {token}"))?;
    let endpoint = if kind == "pull" { "pulls" } else { "issues" };
    let url = format!("{api}/repos/{owner}/{repo}/{endpoint}/{number}");
    Some(Ok(ItemTarget {
        api: sender,
        url,
        kind: kind.clone(),
        number: number.clone(),
        reference: reference.to_owned(),
    }))
}

impl ItemTarget {
    pub(super) fn send(&self, terms: &[String]) -> Result<GithubItem, String> {
        let data = self.api.get("url", &self.url)?;
        let (kind, number, reference) = (&self.kind, &self.number, self.reference.as_str());
        let label = if kind == "pull" { "PR" } else { "issue" };
        let state = if kind == "pull"
            && data["merged_at"]
                .as_str()
                .is_some_and(|stamp| !stamp.is_empty())
        {
            "merged"
        } else {
            data["state"].as_str().unwrap_or("unknown")
        };
        let title = data["title"].as_str().unwrap_or(reference);
        let short =
            careerbrew_policy::outputs::cut(data["title"].as_str().unwrap_or(""), 120, terms);
        Ok(GithubItem {
            title: title.to_owned(),
            notes: vec![format!("{label} #{number} {state}: {short}")],
            updated: data["updated_at"].as_str().unwrap_or("").to_owned(),
        })
    }
}

fn user_connector(vault: &Context, kind: &str) -> Option<Option<serde_json::Value>> {
    let store = vault.store();
    for (path, key) in [
        ("sources.yaml", "sources"),
        ("connectors.yaml", "connectors"),
    ] {
        let map = read_map(&store, &vault.root.join("work").join(path))?;
        let rows = match get(&map, key) {
            None => &[][..],
            Some(Canon::List(rows)) => rows,
            _ => return None,
        };
        for row in rows {
            let fields = plain_map(row)?;
            if matches!(get(fields, "kind"), Some(Canon::Str(found)) if found == kind) {
                return Some(Some(careerbrew_setup::value::from_canon(row)));
            }
        }
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    for (_, path) in careerbrew_setup::redaction::plugin_resources(&plugins, "evidence_sources")? {
        let data = careerbrew_career::peek_yaml(&path, serde_json::json!({})).ok()?;
        for key in ["sources", "connectors"] {
            let rows = match data.get(key) {
                None => continue,
                Some(rows) => rows.as_array()?,
            };
            if let Some(row) = rows
                .iter()
                .find(|row| row.get("kind").and_then(serde_json::Value::as_str) == Some(kind))
            {
                return Some(Some(row.clone()));
            }
        }
    }
    Some(None)
}

fn denied_connector(kind: &str) -> Option<Option<String>> {
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let allowed = policy.get("allowed_connectors")?;
    if allowed.is_null()
        || allowed
            .as_array()?
            .iter()
            .any(|name| name.as_str() == Some(kind))
    {
        Some(None)
    } else {
        Some(Some(format!(
            "{kind} is not in the plugin policy allowed_connectors"
        )))
    }
}

fn no_connector(kind: &str) -> String {
    format!("no {kind} connector (fix: careerbrew connect {kind})")
}

pub(super) struct ProjectReading {
    pub(super) title: String,
    pub(super) notes: Vec<String>,
    changed: usize,
    /// (key, title) of each tracker child with a change.
    pub(super) proposed: Vec<(String, String)>,
}

pub(super) fn project_network_read(
    vault: &Context,
    kind: &str,
    reference: &str,
    stamp: Option<&str>,
    terms: &[String],
) -> Option<Result<ProjectReading, String>> {
    match network_target(vault, kind, reference)? {
        Ok(target) => target.read(stamp, terms),
        Err(reason) => Some(Err(reason)),
    }
}

/// A tracker, chat or doc read, ready to send.
pub(super) struct NetworkTarget {
    api: Api,
    kind: String,
    reference: String,
    /// The tracker's `base_url`; empty for a chat or a doc.
    base: String,
}

/// Everything [`project_network_read`] decides before its first request.
pub(super) fn network_target(
    vault: &Context,
    kind: &str,
    reference: &str,
) -> Option<Result<NetworkTarget, String>> {
    if reference.is_empty()
        || !reference.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || b"-_".contains(&b)
                || (kind == "chat" && b"#.".contains(&b))
        })
    {
        return None;
    }
    source_target(vault, kind, reference)
}

/// [`network_target`] for a reference the caller has checked.
pub(super) fn source_target(
    vault: &Context,
    kind: &str,
    reference: &str,
) -> Option<Result<NetworkTarget, String>> {
    use careerbrew_sources::connectors::jira_auth;
    use serde_json::Value;
    let connector = match kind {
        "tracker" => "jira",
        "chat" => "slack",
        "doc" => "gdocs",
        _ => return None,
    };
    if let Some(reason) = denied_connector(connector)? {
        return Some(Err(reason));
    }
    let Some(config) = user_connector(vault, connector)? else {
        return Some(Err(no_connector(connector)));
    };
    let token = match source_token(kind, config.get("token")?.as_str()?) {
        Ok(token) => token,
        Err(reason) => return Some(Err(reason)),
    };
    let auth = if kind == "tracker" {
        jira_auth(config.get("email").map_or(Some(""), Value::as_str)?, &token)
    } else {
        format!("Bearer {token}")
    };
    let base = if kind == "tracker" {
        let base = config.get("base_url")?.as_str()?.trim_end_matches('/');
        base.to_owned()
    } else {
        String::new()
    };
    let address = match kind {
        "tracker" => base.as_str(),
        "chat" => "https://slack.com/",
        _ => "https://www.googleapis.com/",
    };
    Some(Ok(NetworkTarget {
        api: Api::new(address, auth)?,
        kind: kind.to_owned(),
        reference: reference.to_owned(),
        base,
    }))
}

impl NetworkTarget {
    /// None when the answer has a shape only Python reads.
    pub(super) fn read(
        &self,
        stamp: Option<&str>,
        terms: &[String],
    ) -> Option<Result<ProjectReading, String>> {
        use careerbrew_sources::connectors::quote;
        let (kind, reference) = (self.kind.as_str(), self.reference.as_str());
        macro_rules! fetch {
            ($url:expr) => {
                match self.api.get(kind, &$url) {
                    Ok(answer) => answer,
                    Err(reason) => return Some(Err(reason)),
                }
            };
        }
        let since = stamp.and_then(source_time);
        let after = |time: Option<&str>| match (since, time.and_then(source_time)) {
            (Some(since), Some(time)) => time > since,
            _ => true,
        };
        let search_day = |days| {
            since.and_then(|date| date.date_naive().checked_sub_days(chrono::Days::new(days)))
        };
        let mut proposed = Vec::new();
        let (title, notes, changed) = match kind {
            "tracker" => {
                let base = self.base.as_str();
                let issue = fetch!(format!(
                    "{base}/rest/api/3/issue/{reference}?fields=summary,status,updated,duedate"
                ));
                let fields = &issue["fields"];
                let updated = fields["updated"].as_str().unwrap_or("");
                let status = fields["status"]["name"].as_str().unwrap_or("?");
                let mut note = format!(
                    "status: {status}; updated {}",
                    updated.chars().take(10).collect::<String>()
                );
                if let Some(due) = fields["duedate"].as_str().filter(|due| !due.is_empty()) {
                    note.push_str(&format!("; due {due}"));
                }
                let mut notes = vec![note];
                let jql = match search_day(1) {
                    Some(day) => {
                        format!("parent = {reference} AND updated >= '{day}' ORDER BY updated DESC")
                    }
                    None => format!("parent = {reference}"),
                };
                let data = fetch!(format!(
                    "{base}/rest/api/3/search/jql?jql={}&fields=summary,status,updated&maxResults=50",
                    quote(&jql)
                ));
                let mut count = 0;
                // An answer without its list is empty, as in Python.
                let children = match data.get("issues") {
                    None => &[][..],
                    Some(list) => list.as_array()?,
                };
                for child in children {
                    if after(child["fields"]["updated"].as_str()) {
                        proposed.push((
                            child["key"].as_str()?.to_owned(),
                            child["fields"]["summary"].as_str().unwrap_or("").to_owned(),
                        ));
                        count += 1;
                        if count <= 8 {
                            notes.push(format!(
                                "child {}: {}",
                                child["key"].as_str()?,
                                child["fields"]["status"]["name"].as_str().unwrap_or("?")
                            ));
                        }
                    }
                }
                (
                    fields["summary"].as_str().unwrap_or(reference).to_owned(),
                    notes,
                    usize::from(after(fields["updated"].as_str()))
                        + if stamp.is_some() { count } else { 0 },
                )
            }
            "chat" => {
                let query = match search_day(2) {
                    Some(day) => format!("in:{reference} after:{day}"),
                    None => format!("in:{reference}"),
                };
                let data = fetch!(format!(
                    "https://slack.com/api/search.messages?query={}&count=50&sort=timestamp",
                    quote(&query)
                ));
                if data["ok"].as_bool() != Some(true) {
                    return Some(Err(format!(
                        "slack error: {}",
                        data["error"].as_str().unwrap_or("unknown")
                    )));
                }
                let found = match data["messages"].get("matches") {
                    None => &[][..],
                    Some(list) => list.as_array()?,
                };
                let matched = found
                    .iter()
                    .filter(|message| {
                        let when = message["ts"]
                            .as_str()
                            .and_then(|value| value.parse::<f64>().ok())
                            .and_then(|value| {
                                chrono::DateTime::from_timestamp_micros(
                                    (value * 1_000_000.0).round_ties_even() as i64,
                                )
                            });
                        match (since, when) {
                            (Some(since), Some(when)) => when > since,
                            _ => true,
                        }
                    })
                    .collect::<Vec<_>>();
                let mut notes = vec![format!("{} message(s) since the last check", matched.len())];
                notes.extend(
                    matched
                        .iter()
                        .take(7)
                        .filter_map(|message| message["permalink"].as_str())
                        .filter(|url| !url.is_empty())
                        .map(str::to_owned),
                );
                (reference.to_owned(), notes, matched.len())
            }
            "doc" => {
                let base = format!("https://www.googleapis.com/drive/v3/files/{reference}");
                let meta = fetch!(format!("{base}?fields=name,modifiedTime"));
                let data = fetch!(format!(
                    "{base}/comments?fields=comments(content,modifiedTime,resolved)&pageSize=50"
                ));
                let fresh = data
                    .get("comments")
                    .map_or(Some(&[][..]), |comments| {
                        Some(comments.as_array()?.as_slice())
                    })?
                    .iter()
                    .filter(|comment| {
                        stamp.is_none_or(|stamp| {
                            comment["modifiedTime"].as_str().unwrap_or("") > stamp
                        })
                    })
                    .collect::<Vec<_>>();
                let open = fresh
                    .iter()
                    .filter(|comment| comment["resolved"].as_bool() != Some(true))
                    .collect::<Vec<_>>();
                let date = meta["modifiedTime"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(10)
                    .collect::<String>();
                let mut notes = vec![format!(
                    "modified {date}; {} new comment(s), {} open",
                    fresh.len(),
                    open.len()
                )];
                notes.extend(open.iter().take(7).map(|comment| {
                    let content = comment["content"].as_str().unwrap_or("");
                    format!(
                        "comment: {}",
                        careerbrew_policy::outputs::cut(content, 160, terms)
                    )
                }));
                (
                    meta["name"].as_str().unwrap_or(reference).to_owned(),
                    notes,
                    usize::from(after(meta["modifiedTime"].as_str())) + fresh.len(),
                )
            }
            _ => return None,
        };
        Some(Ok(ProjectReading {
            title,
            notes,
            changed,
            proposed,
        }))
    }
}

fn source_time(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    // A naive time is UTC.
    let (naive, offset) = careerbrew_vault::clock::parse(value).ok()?;
    let ahead = offset.map_or(0, |zone| zone.local_minus_utc());
    Some(naive.and_utc() - chrono::Duration::seconds(ahead.into()))
}

/// `since <first 16 characters of the stamp> UTC`, as the CLI prints it.
fn since_text(stamp: &str) -> String {
    let start: String = stamp.chars().take(16).collect();
    format!("since {} UTC", start.replace('T', " "))
}

/// The pull requests updated after `stamp`, or the reason of a failed read.
fn count_updated(
    pulls: Result<Vec<serde_json::Value>, String>,
    stamp: &str,
) -> Option<Result<usize, String>> {
    let pulls = match pulls {
        Ok(pulls) => pulls,
        Err(error) => return Some(Err(error)),
    };
    let mut count = 0;
    for pull in pulls {
        let updated = pull.as_object()?.get("updated_at");
        let text = match updated {
            Some(serde_json::Value::Null) => "None".to_owned(),
            _ => careerbrew_setup::value::text(updated),
        };
        count += usize::from(text.as_str() > stamp);
    }
    Some(Ok(count))
}

/// A read with every pre-request decision made: it only sends.
/// None: an answer with a shape only Python reads.
type SinceRead = Box<dyn FnOnce() -> Option<Result<usize, String>>>;

fn unread(reason: String) -> SinceRead {
    Box::new(move || Some(Err(reason)))
}

/// `research.read` for a tracker, chat, doc or repo source saved as a link:
/// Python puts the whole link where the key or name goes and reports what
/// the service answers. None: a link that only Python sends as it is.
fn saved_url_since(vault: &Context, kind: &str, reference: &str, stamp: &str) -> Option<SinceRead> {
    // A chat link goes into an encoded query. Elsewhere it is part of the
    // path, and `urllib` drops the fragment before it sends.
    let sent = reference
        .rsplit_once('#')
        .map_or(reference, |(sent, _)| sent);
    let path = kind != "chat";
    // `http.client` refuses a space in a path, then a letter outside ASCII,
    // before it sends.
    let refused = if !path {
        None
    } else if sent.chars().any(|c| c <= ' ' || c == '\x7f') {
        Some("InvalidURL")
    } else {
        (!sent.is_ascii()).then_some("UnicodeEncodeError")
    };
    // Only Python reads some proxy settings of an odd link's address.
    let unread_proxy = |api: &Api| {
        path && refused.is_none()
            && api
                .transport
                .urllib_needs_python(&format!("{}/{sent}", api.address))
    };
    if kind == "repo" {
        return Some(match repo_source_target(vault, reference)? {
            Ok(target) if unread_proxy(&target.api) => return None,
            Ok(target) => match refused {
                Some(class) => unread(target.api.unsent(kind, class)),
                None => repo_read(target, stamp),
            },
            Err(reason) => unread(reason),
        });
    }
    Some(match source_target(vault, kind, reference)? {
        Ok(target) if unread_proxy(&target.api) => return None,
        Ok(target) => match refused {
            Some(class) => unread(target.api.unsent(kind, class)),
            None => item_read(target, stamp),
        },
        Err(reason) => unread(reason),
    })
}

/// [`saved_url_since`] for a source saved as a key or an `owner/name`.
fn saved_key_since(vault: &Context, kind: &str, reference: &str, stamp: &str) -> Option<SinceRead> {
    Some(if kind == "repo" {
        match repo_target(vault, reference)? {
            Ok(target) => repo_read(target, stamp),
            Err(reason) => unread(reason),
        }
    } else {
        match network_target(vault, kind, reference)? {
            Ok(target) => item_read(target, stamp),
            Err(reason) => unread(reason),
        }
    })
}

fn repo_read(target: RepoTarget, stamp: &str) -> SinceRead {
    let stamp = stamp.to_owned();
    Box::new(move || count_updated(target.send(), &stamp))
}

fn item_read(target: NetworkTarget, stamp: &str) -> SinceRead {
    let stamp = stamp.to_owned();
    Box::new(move || {
        let read = target.read(Some(&stamp), &[])?;
        Some(read.map(|reading| reading.changed))
    })
}

/// One source's line, before or after its read.
enum Since {
    Known(&'static str, String),
    Read(String, SinceRead),
}

fn project_since(ctx: &Ctx, name: &str, wanted: Option<&str>) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let say = |text: &str| super::say_text(text, &terms);
    if !ctx.root.join("work").is_dir() || ctx.incomplete_feed_plugins() {
        return None;
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let show = ctx.terminal() || policy.get("agent_may_read_business")?.as_bool()?;
    let reading = project_reading(ctx, &policy)?;
    let vault = vault_context()?;
    let store = vault.store();
    if vault.root != ctx.root || (store.encryption_enabled() && !vault.key_file.is_file()) {
        return None;
    }
    let every = load_projects(&store, &ctx.root)?;
    if let Some(message) = unknown_text(&every, name)? {
        return project_error(ctx, &message);
    }
    let project = plain_map(&every.iter().find(|(n, _)| n == name)?.1)?;
    let Canon::List(sources) = get(project, "sources")? else {
        return None;
    };
    let targets = match checked_references(sources, name, wanted)? {
        Ok(targets) => targets,
        Err(message) => return project_error(ctx, &message),
    };
    // Every source is decided before the first request, so a link that only
    // Python reads hands over unsent.
    let mut found = Vec::new();
    for index in targets {
        let row = plain_map(&sources[index])?;
        let Canon::Str(reference) = get(row, "ref")? else {
            return None;
        };
        let Canon::Str(kind) = get(row, "kind")? else {
            return None;
        };
        // A link or a path may hold letters outside ASCII. A saved link may
        // hold a tab too, and no other control character.
        let checked = if reference.contains("://") {
            let checked = reference.replace('\t', "");
            if !one_line(&checked) {
                return project_error(ctx, &format!("a saved link of {name} holds a line break or another control character (fix: careerbrew data edit work/projects.yaml)"));
            }
            checked
        } else {
            reference.clone()
        };
        if !printable(kind) || !typed_line(&checked) {
            return None;
        }
        let host = if reference.contains("://") {
            super::rust28absorb::refs::python_host(reference)?.to_lowercase()
        } else {
            String::new()
        };
        let blocked = reading.host_reason(&host, kind);
        let reason = match get(row, "reference") {
            Some(Canon::Bool(true)) => "marked as a reference".to_owned(),
            Some(Canon::Bool(false)) => String::new(),
            None | Some(Canon::Null) => blocked.clone(),
            _ => return None,
        };
        let checked = get(row, "checked_at").filter(|value| truthy(value));
        let since = if !reason.is_empty() {
            Since::Known("reference", format!("skipped: {reason}"))
        } else if let Some(checked) = checked {
            let Canon::Str(stamp) = checked else {
                return None;
            };
            let file_changed =
                careerbrew_memory::research::file_change(&ctx.root, kind, reference, Some(stamp));
            if let Some(changed) = file_changed {
                stamp_secs(stamp)?;
                let when = since_text(stamp);
                if changed {
                    Since::Known("changed", format!("1 change(s) {when}"))
                } else {
                    Since::Known("unchanged", when)
                }
            } else if kind == "url" {
                Since::Known(
                    "unknown",
                    "why: a url source has no change date: read it".to_owned(),
                )
            } else if !show {
                Since::Known(
                    "unknown",
                    format!("why: {}", careerbrew_memory::research::READING_OFF),
                )
            } else if !blocked.is_empty() {
                // `research.read` refuses a sign-in link before any request,
                // also one that the person chose to track.
                Since::Known("unknown", format!("why: {blocked}"))
            } else if reading.host_reader(&host, kind, reference)? == "agent" {
                Since::Known("unknown", format!("why: the agent reads {kind} sources itself (plugin agent_reads), so careerbrew never fetches them"))
            } else {
                let send = if reference.contains("://") {
                    saved_url_since(&vault, kind, reference, stamp)?
                } else {
                    saved_key_since(&vault, kind, reference, stamp)?
                };
                Since::Read(since_text(stamp), send)
            }
        } else {
            Since::Known("never read", "never checked".to_owned())
        };
        found.push((kind.clone(), reference.clone(), since));
    }
    let mut out = say(&format!(
        "{name}: what changed since each source's last check (nothing stamped)"
    ));
    let (mut todo, mut tracked, mut changed_count) = (0, 0, 0);
    for (kind, reference, since) in found {
        let (state, detail) = match since {
            Since::Known(state, detail) => (state, detail),
            Since::Read(when, send) => match send()
                .unwrap_or_else(|| Err(format!("{kind} could not be read (KeyError)")))
            {
                Ok(0) => ("unchanged", when),
                Ok(count) => ("changed", format!("{count} change(s) {when}")),
                Err(reason) => ("unknown", format!("why: {reason}")),
            },
        };
        tracked += usize::from(state != "reference");
        todo += usize::from(matches!(state, "changed" | "never read" | "unknown"));
        changed_count += usize::from(state == "changed");
        out.push_str(&say(&format!(
            "  {state:<10} {kind:<8} {reference}  {detail}"
        )));
    }
    if todo == 0 {
        out.push_str(&say(&format!(
            "nothing changed in {tracked} source(s): no read needed now"
        )));
    } else {
        out.push_str(&say(&format!("read these {todo} of {tracked} (changed, never read, unknown), then stamp each one you read: careerbrew work project check {name} <ref> --status \"<one line>\"")));
    }
    emit_json(
        ctx,
        "work.project",
        &[
            ("action", quoted("since")),
            ("count", changed_count.to_string()),
            ("status", quoted("ok")),
        ],
    );
    said(out, 0)
}

fn checked_references(
    sources: &[Canon],
    name: &str,
    wanted: Option<&str>,
) -> Option<Result<Vec<usize>, String>> {
    if let Some(wanted) = wanted {
        match reference_targets(sources, wanted)? {
            Ok(indices) if !indices.is_empty() => return Some(Ok(indices)),
            Ok(_) if wanted.is_empty() => {}
            Ok(_) => {
                return Some(Err(format!(
                    "{name} has no source {wanted} (see `careerbrew work project show {name}`)"
                )))
            }
            Err(message) => return Some(Err(message.into())),
        }
        return Some(Err(no_sources(name)));
    }
    Some(if sources.is_empty() {
        Err(no_sources(name))
    } else {
        Ok((0..sources.len()).collect())
    })
}

fn no_sources(name: &str) -> String {
    format!("{name} has no sources yet (fix: `careerbrew work project source {name} <kind> <ref>`)")
}

fn project_check(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let status = args.text("status").unwrap_or("");
    if args.flag("since") {
        if status.is_empty() {
            return project_since(ctx, name, args.text("ref"));
        }
        return project_error(ctx, &format!("--since stamps nothing, so it takes no --status (fix: read what changed, then `careerbrew work project check {name} <ref> --status ...`)"));
    }
    // Counted in characters, so any language gets the same room.
    if !status_line(status) || status.chars().count() > 200 {
        return writer_early_error(ctx, "status is one line of at most 200 characters");
    }
    let wanted = args.text("ref");
    if wanted.is_some_and(|r| !typed_line(r)) {
        return None;
    }
    super::rust16::pin_clock(&ctx.root)?;
    let stamp = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    project_write(ctx, |store| {
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        let Canon::List(sources) = get_mut(record, "sources")? else {
            return None;
        };
        let targets = match checked_references(sources, name, wanted)? {
            Ok(targets) => targets,
            Err(message) => return Some(Change::Error(message)),
        };
        let hits = targets.len();
        for index in targets {
            let Canon::Map(source) = &mut sources[index] else {
                return None;
            };
            put(source, "checked_at", Canon::Str(stamp.clone()));
            pop(source, "stale_reason");
            if !status.is_empty() {
                put(source, "status", Canon::Str(status.into()));
            }
        }
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: format!("checked {hits} source(s) of {name}\n"),
            event: Some(vec![
                ("action", quoted("check")),
                ("count", hits.to_string()),
                ("status", quoted("ok")),
            ]),
        })
    })
}

fn project_prd(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    if let Some(check) = args.text("check").filter(|c| !c.is_empty()) {
        return check_document(ctx, check, Document::Prd(None));
    }
    let slot = match args.get("slot") {
        Value::Missing => None,
        Value::Number(slot) => {
            let value: f64 = slot.parse().ok()?;
            if !(0.0 < value && value <= 520.0) {
                let shown = careerbrew_projects::python_g(value);
                // Python exits without emitting a row for a bad plan slot.
                return Some(Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error: --slot is the plan slot in dev weeks, more than 0 and at most 520 (got {shown})\n"
                    ),
                    // Python's web app answers 2 for a `SystemExit` message.
                    code: if ctx.owner_in_web_app() { 2 } else { 1 },
                    emit_event: false,
                });
            }
            Some(value)
        }
        _ => return None,
    };
    project_outline(ctx, name, Document::Prd(slot))
}

// ---------- project writers: next, reference, memory, set ----------

/// What one `@_writes` writer does with the records it loaded.
#[derive(PartialEq)]
enum Change {
    PermissionDenied,
    /// `ProjectError` with its message: nothing is saved.
    Error(String),
    /// The `projects.yaml` text `_save` writes, the lines `cmd_work_project`
    /// prints, and the fields of the `work.project` row the writer emits.
    Save {
        yaml: String,
        out: String,
        event: Option<Vec<(&'static str, String)>>,
    },
}

enum Saved {
    Yes,
    Denied,
    Unknown,
}

/// Saves the records under the caller's lock. A trace receipt can fail after
/// the atomic rename, so a failed write is checked against the committed text:
/// a write never goes to Python, which would save it again.
fn save_confirmed(store: &Store, file: &std::path::Path, yaml: &str) -> Saved {
    // Only create a key under the lock.
    let Err(error) = store
        .prepare_write_key()
        .and_then(|()| store.write_text(file, yaml))
    else {
        return Saved::Yes;
    };
    if matches!(error, careerbrew_vault::atomic::StoreError::Io(e) if e.kind() == std::io::ErrorKind::PermissionDenied)
    {
        return Saved::Denied;
    }
    let committed = store.read_text(file, None, false).ok().flatten();
    if committed.as_deref() == Some(yaml) {
        Saved::Yes
    } else {
        Saved::Unknown
    }
}

const UNCONFIRMED: &str =
    "could not confirm the project write; check work project show before trying again";

fn denied(ctx: &Ctx) -> Option<Outcome> {
    cli_error(
        ctx,
        "work.project",
        "permissionerror",
        "permission denied saving work/projects.yaml",
    )
}

/// Runs a writer the way `@_writes` does: decide before any write (a
/// refusal leaves the folder alone), then take the lock, decide again from
/// the records read under it, and act on that decision: it holds what
/// another writer saved in between.
fn project_write(ctx: &Ctx, plan: impl Fn(&Store) -> Option<Change>) -> Option<Outcome> {
    project_write_after(ctx, plan, |_| Some(()))
}

/// `project_write` for a writer that makes a file of its own: `make` runs
/// only under the lock, just before the records are saved.
fn project_write_after(
    ctx: &Ctx,
    plan: impl Fn(&Store) -> Option<Change>,
    make: impl Fn(&Store) -> Option<()>,
) -> Option<Outcome> {
    project_write_event(ctx, "work.project", plan, make)
}

fn project_write_event(
    ctx: &Ctx,
    event_name: &str,
    plan: impl Fn(&Store) -> Option<Change>,
    make: impl Fn(&Store) -> Option<()>,
) -> Option<Outcome> {
    let vault = vault_context()?;
    let store = vault.store();
    if !(ctx.root.join("work").is_dir() || absent(&ctx.root.join("work"))) {
        return None;
    }
    let first = plan(&store)?;
    if matches!(&first, Change::Error(message) if !one_line(message) || (!printable(message) && !super::unowned::utf8_stdout()))
    {
        return None;
    }
    let file = ctx.root.join("work").join("projects.yaml");
    #[cfg(test)]
    competing_writer::before_lock(&file);
    let done = under_lock(ctx, || -> Option<Change> {
        let again = plan(&store)?;
        if let Change::Save { yaml, .. } = &again {
            if make(&store).is_none() {
                return Some(Change::Error(
                    "could not confirm the companion file write; check the project before retrying"
                        .into(),
                ));
            }
            match save_confirmed(&store, &file, yaml) {
                Saved::Yes => {}
                Saved::Denied => return Some(Change::PermissionDenied),
                Saved::Unknown => return Some(Change::Error(UNCONFIRMED.into())),
            }
        }
        Some(again)
    })??;
    match done {
        Change::PermissionDenied => denied(ctx),
        Change::Error(message) => project_error(ctx, &message),
        Change::Save { out, event, .. } => {
            if let Some(fields) = event {
                emit_json(ctx, event_name, &fields);
            }
            said(out, 0)
        }
    }
}

/// One `say` per entry. A gate and its fix share one redaction call.
fn prep_lines(name: &str, readiness: &Canon) -> Option<Vec<String>> {
    let readiness = careerbrew_setup::value::from_canon(readiness);
    let ready = readiness["ready"].as_bool()?;
    let label = if ready { "READY" } else { "not ready" };
    let event = readiness["event_on"].as_str()?;
    let mut when = String::new();
    if !event.is_empty() {
        when = format!(", event on {event}");
        if !ready {
            when.push_str(" (plan open gates the workday before, or before a known start time)");
        }
    }
    let mut lines = vec![format!(
        "{name}: {label}: {} of {} gates pass{when}",
        readiness["done"], readiness["total"],
    )];
    for gate in readiness["gates"].as_array()? {
        let state = if gate["done"].as_bool()? {
            "done"
        } else {
            "open"
        };
        let key = gate["gate"].as_str()?;
        let text = gate["text"].as_str()?;
        let mut line = format!("  {state}  {key:<9} {text}");
        let note = gate["note"].as_str()?;
        if !note.is_empty() {
            line.push_str(&format!(" ({note})"));
        }
        let fix = gate["fix"].as_str()?;
        if !fix.is_empty() {
            line.push_str(&format!("\n        fix: {fix}"));
        }
        lines.push(line);
    }
    Some(lines)
}

fn set_prep_gate(
    record: &mut Pairs,
    name: &str,
    gate: &str,
    refs: &[String],
    undo: bool,
    stamp: &str,
) -> Option<Result<(), String>> {
    const MARKED: &[&str] = &["tool", "links", "questions"];
    if !MARKED.contains(&gate) {
        return Some(Err(if gate == "quiz" {
            format!("the quiz gate is not marked by hand: careerbrew work project quiz {name} --asked <n> --missed <n>")
        } else {
            format!("unknown gate {gate}; mark one of {}", MARKED.join(", "))
        }));
    }
    if (gate == "links") == refs.is_empty() {
        return Some(Err(if gate == "links" {
            format!("name each link you read: careerbrew work project gate {name} links <ref> [<ref> ...]")
        } else {
            format!(
                "only the links gate takes refs (fix: careerbrew work project gate {name} {gate})"
            )
        }));
    }
    use careerbrew_projects::views::{list_or_empty, map_or_empty};
    let mut marks = map_or_empty(get(record, "gates"))?.to_vec();
    let value = if undo { "" } else { stamp };
    if gate == "links" {
        let mut known = Vec::new();
        for source in list_or_empty(get(record, "sources"))? {
            let source = plain_map(source)?;
            if !matches!(get(source, "kind"), Some(Canon::Str(kind)) if kind == "memory") {
                let Canon::Str(reference) = get(source, "ref")? else {
                    return None;
                };
                known.push(reference);
            }
        }
        if let Some(missing) = refs.iter().find(|reference| !known.contains(reference)) {
            return Some(Err(format!("{name} has no link {missing} (add it first: careerbrew work project source {name} url {missing})")));
        }
        let mut read = map_or_empty(get(&marks, "links"))?.to_vec();
        for reference in refs {
            put_opt(&mut read, reference, value);
        }
        if read.is_empty() {
            pop(&mut marks, "links");
        } else {
            put(&mut marks, "links", Canon::Map(read));
        }
    } else {
        put_opt(&mut marks, gate, value);
    }
    if marks.is_empty() {
        pop(record, "gates");
    } else {
        put(record, "gates", Canon::Map(marks));
    }
    Some(Ok(()))
}

fn keep_prep_quiz(
    record: &mut Pairs,
    asked: i64,
    missed: i64,
    stamp: &str,
) -> Option<Result<(), String>> {
    const KEPT: usize = 20;
    if !(1..=500).contains(&asked) || !(0..=asked).contains(&missed) {
        return Some(Err(format!("a quiz asks 1 to 500 questions and misses 0 to all of them (got --asked {asked} --missed {missed})")));
    }
    let mut quizzes = careerbrew_projects::views::list_or_empty(get(record, "quizzes"))?.to_vec();
    if let Some(last) = quizzes.last() {
        let last = int_of(get(plain_map(last)?, "missed"))?;
        if last > asked {
            return Some(Err(format!("the last quiz had {last} miss(es): a re-quiz asks each of them again, so --asked is at least {last}")));
        }
    }
    quizzes.drain(..quizzes.len().saturating_sub(KEPT - 1));
    quizzes.push(Canon::Map(vec![
        (Canon::Str("at".into()), Canon::Str(stamp.into())),
        (Canon::Str("asked".into()), Canon::Int(asked.into())),
        (Canon::Str("missed".into()), Canon::Int(missed.into())),
    ]));
    put(record, "quizzes", Canon::List(quizzes));
    Some(Ok(()))
}

fn project_prep(command: &str, args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let name = printable_name(args)?;
    super::rust16::pin_clock(&ctx.root)?;
    let stamp = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let write = |store: &Store| {
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        if shown_text(record, "kind")? != "prep" {
            return Some(Change::Error(format!("{name} is not a prep project (fix: careerbrew work project set {name} --kind prep)")));
        }
        careerbrew_projects::views::prep(name, record)?;
        let mut lines = Vec::new();
        let event = if command == "work.project.gate" {
            let gate = nonempty_text(args, "gate")?;
            let refs = args.list("refs");
            let undo = args.flag("undo");
            if let Err(message) = set_prep_gate(record, name, gate, refs, undo, &stamp)? {
                return Some(Change::Error(message));
            }
            vec![
                ("action", quoted("gate")),
                ("status", quoted("ok")),
                ("step", quoted(gate)),
                ("undo", undo.to_string()),
            ]
        } else {
            let asked = args.int("asked")?;
            let missed = args.int("missed")?;
            if let Err(message) = keep_prep_quiz(record, asked, missed, &stamp)? {
                return Some(Change::Error(message));
            }
            let ready = careerbrew_projects::views::prep(name, record)?;
            let ready = careerbrew_setup::value::from_canon(&ready);
            let score = (ready["quiz"]["score"].as_f64()? * 100.0).round_ties_even();
            lines.push(format!(
                "{name}: quiz stored: score {score:.0}% ({} of {asked}), {missed} miss(es)",
                asked - missed
            ));
            if missed != 0 {
                lines.push(format!("re-quiz the {missed} miss(es), then store it: careerbrew work project quiz {name} --asked {missed} --missed <n>"));
            }
            vec![
                ("action", quoted("quiz")),
                ("status", quoted(if missed == 0 { "ok" } else { "fail" })),
                ("asked", asked.to_string()),
                ("missed", missed.to_string()),
            ]
        };
        lines.extend(prep_lines(
            name,
            &careerbrew_projects::views::prep(name, record)?,
        )?);
        if !lines.iter().all(|line| printable_lines(line)) {
            return None;
        }
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: lines
                .iter()
                .map(|line| super::say_text(line, terms))
                .collect(),
            event: Some(event),
        })
    };
    let outcome = project_write_event(ctx, "work.prep", write, |_| Some(()))?;
    if outcome.code == 0 {
        Some(outcome)
    } else {
        super::said(outcome, terms, Said::One)
    }
}

/// Check prep readiness under the same writer plan as the status change.
fn project_status(command: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let (inactive, reason) = match command {
        "work.project.archive" => (true, "archived"),
        "work.project.deactivate" => (true, args.text("reason")?.trim()),
        "work.project.unarchive" | "work.project.activate" => (false, ""),
        _ => return None,
    };
    if reason.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
        return None;
    }
    super::rust16::pin_clock(&ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root);
    let stamp = now
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    // `archived_at` keeps UTC; `status_since` is the day on the owner's clock.
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let local_day = |text: String| {
        careerbrew_vault::clock::aware_at(&text)
            .map_or(text, |at| at.with_timezone(&zone).date_naive().to_string())
    };
    let out = |status| {
        match command {
        "work.project.archive" => format!("{name} archived: off the watch list, never stale; its record and notes stay (undo: careerbrew work project unarchive {name})\n"),
        "work.project.unarchive" => format!("{name} is watched again: its sources go stale after their limit\n"),
        _ => format!("{name} is now {status}\n"),
    }
    };
    project_write(ctx, |store| {
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        let kind = shown_text(record, "kind")?;
        match kind.as_str() {
            // Archiving a promise also sets its closure state.
            "promise" if matches!(command, "work.project.archive" | "work.project.unarchive") => {
                let mut promise = match get(record, "promise") {
                    None => Vec::new(),
                    Some(value) => plain_map(value)?.clone(),
                };
                if inactive {
                    if !get(record, "archived_at").is_some_and(truthy) {
                        put(record, "archived_at", Canon::Str(stamp.clone()));
                    }
                    if get(&promise, "closed").is_none() {
                        put(&mut promise, "closed", Canon::Str("done".into()));
                    }
                } else {
                    pop(record, "archived_at");
                    pop(&mut promise, "closed");
                }
                put(record, "promise", Canon::Map(promise));
                return Some(Change::Save {
                    yaml: save_yaml(&every)?,
                    out: out(""),
                    event: Some(vec![
                        (
                            "action",
                            quoted(if inactive { "archive" } else { "unarchive" }),
                        ),
                        ("status", quoted("ok")),
                    ]),
                });
            }
            "promise" => {
                return Some(Change::Error(
                    "use the promise commands to change a commitment".into(),
                ))
            }
            _ => {}
        }
        if inactive
            && (reason.is_empty()
                || reason.chars().count() > 500
                || reason.contains(['\n', '\r', '\x0b', '\x0c', '\u{85}', '\u{2028}', '\u{2029}']))
        {
            return Some(Change::Error(
                "give a one-line reason of 1 to 500 characters".into(),
            ));
        }
        if kind == "prep" && inactive && !args.flag("force") {
            let ready = careerbrew_projects::views::prep(name, record)?;
            let ready = careerbrew_setup::value::from_canon(&ready);
            let open: Vec<_> = ready["gates"]
                .as_array()?
                .iter()
                .filter(|gate| gate["done"].as_bool() == Some(false))
                .collect();
            if let Some(first) = open.first() {
                let gates = open
                    .iter()
                    .map(|gate| gate["gate"].as_str())
                    .collect::<Option<Vec<_>>>()?
                    .join(", ");
                return Some(Change::Error(format!("{name} is not ready: {} of {} gate(s) open ({gates}); fix: {} (the event was cancelled? archive it with --force)", open.len(), ready["total"], first["fix"].as_str()?)));
            }
        }
        // Older records only have archived_at and created_at. A repeated
        // request keeps the original date, even if the reason changed.
        let archived = shown_text(record, "archived_at")?;
        let previous = if archived.is_empty() {
            state_text(record, "status", "active")?
        } else {
            "inactive".into()
        };
        let status = if inactive { "inactive" } else { "active" };
        let mut since = String::new();
        if previous == status {
            let fallback = if archived.is_empty() {
                shown_text(record, "created_at")?
            } else {
                archived.clone()
            };
            since = state_text(record, "status_since", &local_day(fallback))?;
        }
        if since.is_empty() {
            since = now.date_naive().to_string();
        }
        since.truncate(10);
        if !inactive {
            pop(record, "archived_at");
        } else if archived.is_empty() {
            put(record, "archived_at", Canon::Str(stamp.clone()));
        }
        put(record, "status", Canon::Str(status.into()));
        put(record, "status_reason", Canon::Str(reason.into()));
        put(record, "status_since", Canon::Str(since));
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: out(status),
            event: Some(vec![
                (
                    "action",
                    quoted(if inactive { "archive" } else { "unarchive" }),
                ),
                ("status", quoted("ok")),
            ]),
        })
    })
}

/// `store.write_yaml(path(), {"projects": projects})`.
pub(super) fn save_yaml(every: &[(String, Canon)]) -> Option<String> {
    let projects = every
        .iter()
        .map(|(name, record)| (Canon::Str(name.clone()), record.clone()))
        .collect();
    crate::pyyaml::safe_dump(&Canon::Map(vec![(
        Canon::Str("projects".into()),
        Canon::Map(projects),
    )]))
}

/// The named record as a map of distinct string keys, to change in place.
pub(super) fn record_mut<'a>(
    every: &'a mut [(String, Canon)],
    name: &str,
) -> Option<&'a mut Pairs> {
    let record = &mut every.iter_mut().find(|(n, _)| n == name)?.1;
    plain_map(record)?;
    match record {
        Canon::Map(pairs) => Some(pairs),
        _ => None,
    }
}

pub(super) fn get_mut<'a>(pairs: &'a mut Pairs, key: &str) -> Option<&'a mut Canon> {
    pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// `p[key] = value`: a key already there keeps its place.
pub(super) fn put(pairs: &mut Pairs, key: &str, value: Canon) {
    match get_mut(pairs, key) {
        Some(slot) => *slot = value,
        None => pairs.push((Canon::Str(key.into()), value)),
    }
}

pub(super) fn pop(pairs: &mut Pairs, key: &str) {
    pairs.retain(|(k, _)| !matches!(k, Canon::Str(k) if k == key));
}

/// `projects._put`: an empty value leaves the record.
fn put_opt(pairs: &mut Pairs, key: &str, value: &str) {
    if value.is_empty() {
        pop(pairs, key);
    } else {
        put(pairs, key, Canon::Str(value.into()));
    }
}

/// The task ids `priorities.load()` reads, when every task is a map with
/// a string id and no old `link` field (`_migrate` would rewrite it).
pub(super) fn task_ids(store: &Store, root: &Path) -> Option<Vec<String>> {
    let top = read_map(store, &root.join("work").join("tasks.yaml"))?;
    let tasks = match get(&top, "tasks") {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    tasks
        .iter()
        .map(|task| {
            let pairs = plain_map(task)?;
            if get(pairs, "link").is_some() {
                return None;
            }
            match get(pairs, "id") {
                Some(Canon::Str(id)) => Some(id.clone()),
                _ => None,
            }
        })
        .collect()
}

fn nonempty_text<'a>(args: &'a Parsed, key: &str) -> Option<&'a str> {
    args.text(key).filter(|t| !t.is_empty() && printable(t))
}

/// `work project next <name> <task>`: `projects.link_task`.
fn project_next(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let task = nonempty_text(args, "task")?;
    project_write(ctx, |store| {
        let ids = task_ids(store, &ctx.root)?;
        if !ids.iter().any(|id| id == task) {
            return Some(Change::Error(format!(
                "unknown task {task} (fix: `careerbrew work task \"<title>\" --hours <h>` first)"
            )));
        }
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        if get_mut(record, "tasks").is_some_and(|tasks| !matches!(tasks, Canon::List(_))) {
            return blame("has a non-list tasks field");
        }
        let Some(Canon::List(tasks)) = get_mut(record, "tasks") else {
            return None;
        };
        let id = Canon::Str(task.into());
        if !tasks.contains(&id) {
            tasks.push(id);
        }
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: format!("next step {task} linked to {name}\n"),
            event: None,
        })
    })
}

/// Keep source selectors within the saved kind. A literal match takes
/// precedence over aliases, including an explicitly reference-only URL.
fn reference_targets(sources: &[Canon], wanted: &str) -> Option<Result<Vec<usize>, &'static str>> {
    let fields = sources
        .iter()
        .map(super::rust28absorb::kind_ref)
        .collect::<Option<Vec<_>>>()?;
    let literal: Vec<_> = fields
        .iter()
        .enumerate()
        .filter_map(|(index, (_, reference))| (*reference == wanted).then_some(index))
        .collect();
    if !literal.is_empty() {
        return Some(Ok(literal));
    }
    let normalize = |kind: &str, reference: &str| {
        let reference = reference.trim();
        if reference.starts_with('~') {
            return None;
        }
        if kind == "memory" {
            return Some(Some(reference.to_owned()));
        }
        if !printable(reference) || reference.contains("://") {
            return Some(super::rust28absorb::refs::outside_ascii(kind, reference)?.ok());
        }
        Some(match careerbrew_memory::research::detect(reference) {
            Ok((found, canonical)) if found == kind => Some(canonical),
            Ok(_) if reference.contains("://") && kind != "url" => None,
            _ => Some(reference.to_owned()),
        })
    };
    let mut found_kind = None;
    let mut targets = Vec::new();
    for (index, (kind, reference)) in fields.into_iter().enumerate() {
        if kind == "url"
            && get(plain_map(&sources[index])?, "reference") == Some(&Canon::Bool(true))
        {
            continue;
        }
        if kind == "doc" && Path::new(reference).is_absolute() && !wanted.contains("://") {
            let value = wanted.trim();
            let candidate = if let Some(rest) = value.strip_prefix("~/") {
                PathBuf::from(std::env::var_os("HOME")?).join(rest.trim_start_matches('/'))
            } else if value.starts_with('~') {
                return None;
            } else {
                PathBuf::from(value)
            };
            let target = if candidate
                .components()
                .any(|part| part == Component::ParentDir)
            {
                candidate.canonicalize().ok()?
            } else {
                careerbrew_reports::resolve(&candidate)
            };
            let saved = careerbrew_reports::resolve(Path::new(reference));
            if target == saved {
                if found_kind.is_some_and(|found| found != kind) {
                    return Some(Err("source alias matches multiple source kinds; use the exact saved ref from work project show"));
                }
                found_kind = Some(kind);
                targets.push(index);
            }
            continue;
        }
        if let Some(origin) = normalize(kind, reference)? {
            if normalize(kind, wanted)?.as_ref() == Some(&origin) {
                if found_kind.is_some_and(|found| found != kind) {
                    return Some(Err("source alias matches multiple source kinds; use the exact saved ref from work project show"));
                }
                found_kind = Some(kind);
                targets.push(index);
            }
        }
    }
    Some(Ok(targets))
}

/// `work project reference <name> <ref> [--off]`: `projects.set_reference`.
fn project_reference(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let wanted = args
        .text("ref")
        .filter(|text| !text.is_empty() && typed_line(text))?;
    let off = args.flag("off");
    project_write(ctx, |store| {
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        let Some(Canon::List(sources)) = get_mut(record, "sources") else {
            return None;
        };
        let targets = match reference_targets(sources, wanted)? {
            Ok(targets) => targets,
            Err(message) => return Some(Change::Error(message.into())),
        };
        let count = targets.len();
        if count == 0 {
            return Some(Change::Error(format!(
                "{name} has no source {wanted} (see `careerbrew work project show {name}`)"
            )));
        }
        for index in targets {
            let Canon::Map(pairs) = &mut sources[index] else {
                return None;
            };
            put(pairs, "reference", Canon::Bool(!off));
            pop(pairs, "stale_reason");
        }
        let out = if off {
            format!("{name}: {wanted} is tracked again: it goes stale after the project's limit (read it, then careerbrew work project check {name} {wanted})\n")
        } else {
            format!("{name}: {wanted} is a reference now: careerbrew never reads it and it never goes stale\n")
        };
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out,
            event: Some(vec![
                ("action", quoted("reference")),
                ("count", count.to_string()),
                ("status", quoted("ok")),
            ]),
        })
    })
}

/// What `projects.memory_path` returns, and the research log it starts.
struct Memory {
    value: String,
    log: Option<PathBuf>,
}

/// True when the store decides the seal of `log` as Python does: no `..`
/// and no symlink on the way, and the data root spelled so that "inside
/// it" reads the same from the text and from the real path. The log does
/// not exist yet, so the store can only compare text.
fn seal_is_certain(root: &Path, log: &Path) -> bool {
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    !log.components().any(|part| part == Component::ParentDir)
        && !log.ancestors().any(|step| {
            std::fs::symlink_metadata(step).is_ok_and(|meta| meta.file_type().is_symlink())
        })
        && log.starts_with(root) == log.starts_with(&real)
}

/// The error of `projects.memory_path` for a `MEMORY.md` index; `expanded`
/// is `typed` with the home folder filled in.
fn index_refusal(name: &str, typed: &str, expanded: &str) -> Option<String> {
    let path = Path::new(expanded);
    if path.file_name()?.to_str()? != "MEMORY.md" {
        return None;
    }
    let log = path.with_file_name(format!("{name}-research-log.md"));
    let log = super::pathlib_str(log.to_str()?);
    Some(format!("{typed} is an agent memory index; notes would bloat it (fix: use {log}, and add this one line to the index: - [{name} research log]({name}-research-log.md) — dated notes from careerbrew)"))
}

/// Keep the typed path for display. Resolve an existing folder when a
/// symlink or parent component could change whether the store seals its log.
fn memory_target(root: &Path, name: &str, path: &str) -> Option<Memory> {
    if path.is_empty() {
        return Some(Memory {
            value: String::new(),
            log: None,
        });
    }
    let folder = path.ends_with('/') || Path::new(path).is_dir();
    // `Path` writes `./notes` as `notes`.
    let path = match path.strip_prefix("./") {
        Some(rest) if !rest.is_empty() => rest,
        _ => path,
    };
    let typed = match path.strip_suffix('/') {
        Some(head) if folder => head,
        _ => path,
    };
    let odd = typed.is_empty()
        || typed.contains("//")
        || typed.contains("/./")
        || typed.starts_with("./")
        || typed.ends_with("/.")
        || typed.ends_with('/')
        || typed == "."
        || typed.starts_with('~');
    if odd || !typed_line(typed) {
        return None;
    }
    let last = typed.rsplit('/').next()?;
    if last == "MEMORY.md" {
        return None;
    }
    if !folder {
        return (last != "..").then(|| Memory {
            value: typed.to_owned(),
            log: None,
        });
    }
    if !valid_name(name) {
        return None;
    }
    let log = format!("{typed}/{name}-research-log.md");
    // A relative folder is read from the current one, as Python reads it; the
    // saved text stays as typed.
    let here = std::env::current_dir().ok()?;
    let full = here.join(&log);
    let destination = if seal_is_certain(root, &full) {
        full
    } else {
        let resolved_root = root.canonicalize().ok()?;
        let parent = here.join(typed).canonicalize().ok()?;
        let resolved = parent.join(format!("{name}-research-log.md"));
        match resolved.strip_prefix(&resolved_root) {
            Ok(relative) => root.join(relative),
            Err(_) => resolved,
        }
    };
    Some(Memory {
        log: Some(destination),
        value: log,
    })
}

/// Starts the research log when it is not there yet. The store seals it
/// inside the data root. An existing log is never rewritten.
fn start_log(store: &Store, name: &str, memory: &Memory) -> Option<()> {
    let Some(log) = &memory.log else {
        return Some(());
    };
    if log.exists() {
        return Some(());
    }
    std::fs::create_dir_all(log.parent()?).ok()?;
    let head = format!(
        "# {name} research log\n\nDated notes written by careerbrew (work project absorb and checkup).\n"
    );
    store.write_text(log, &head).ok()
}

/// `work project memory <name> <path>`: `projects.set_memory`.
fn project_memory(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let path = args.text("path")?;
    if !printable(name) {
        return writer_error(ctx, |every| unknown_text(every, name)?);
    }
    let expanded = if path == "~" || path.starts_with("~/") {
        let home = std::env::var("HOME").ok()?;
        format!("{}{}", home.trim_end_matches('/'), &path[1..])
    } else if path.starts_with('~') {
        return None;
    } else {
        path.to_owned()
    };
    if let Some(message) = index_refusal(name, path, &expanded) {
        return writer_error(ctx, |every| {
            Some(unknown_text(every, name)?.unwrap_or_else(|| message.clone()))
        });
    }
    let mut memory = memory_target(&ctx.root, name, &expanded)?;
    if memory.log.is_none() {
        memory.value = path.to_owned();
    }
    project_write_after(
        ctx,
        |store| {
            let mut every = load_projects(store, &ctx.root)?;
            if let Some(message) = unknown_text(&every, name)? {
                return Some(Change::Error(message));
            }
            put(
                record_mut(&mut every, name)?,
                "memory",
                Canon::Str(memory.value.clone()),
            );
            Some(Change::Save {
                yaml: save_yaml(&every)?,
                out: format!("memory for {name} set\n"),
                event: None,
            })
        },
        |store| start_log(store, name, &memory),
    )
}

/// A record's `parent`, as `p.get("parent") or ""`, when it is a string.
fn parent_of(record: &Canon) -> Option<String> {
    match get(plain_map(record)?, "parent") {
        None => Some(String::new()),
        Some(value) if !truthy(value) => Some(String::new()),
        Some(Canon::Str(parent)) => Some(parent.clone()),
        Some(_) => None,
    }
}

/// A record's `links`, as `p.get("links") or []`, when it is a list of
/// strings.
fn links_of(record: &Canon) -> Option<Vec<String>> {
    match get(plain_map(record)?, "links") {
        None => Some(Vec::new()),
        Some(value) if !truthy(value) => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(link) => Some(link.clone()),
                _ => None,
            })
            .collect(),
        Some(_) => None,
    }
}

/// Normal calendar days with an optional local start time.
fn prep_event_day(value: &str) -> Option<String> {
    let value = value.trim();
    if !value.is_ascii() {
        return None;
    }
    let (day, clock) = value
        .split_once('T')
        .map_or((value, None), |(day, clock)| (day, Some(clock)));
    let expanded = if clock.is_some() && day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..])
    } else {
        day.to_owned()
    };
    if !super::rust28absorb::valid_day(&expanded) {
        return None;
    }
    if let Some(clock) = clock {
        let b = clock.as_bytes();
        if b.len() != 5
            || b[2] != b':'
            || ![b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit)
            || clock[..2].parse::<u8>().ok()? > 23
            || clock[3..].parse::<u8>().ok()? > 59
        {
            return None;
        }
        return Some(format!("{expanded}T{clock}"));
    }
    Some(expanded)
}

/// Python's words for an event day or time that it surely refuses.
fn event_day_refusal(value: &str) -> Option<String> {
    let typed = value.trim_matches(' ');
    let (day, clock) = typed
        .split_once('T')
        .map_or((typed, false), |(day, _)| (day, true));
    let bad_day = matches!(iso_day(day), Day::Invalid);
    let bad_time = clock && prep_event_day(day).is_some();
    (bad_day || bad_time).then_some(())?;
    Some(format!(
        "the event day looks like 2026-11-03, not {}",
        py_repr(value)?
    ))
}

/// Set project details, graph links, a prep event day or a quiet date.
fn project_set(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let quiet = args.text("quiet_until");
    let generation = match quiet {
        Some(value) if value.is_ascii() && super::rust28absorb::valid_day(value) => Some(
            careerbrew_projects::projects::new_record()["incarnation_id"]
                .as_str()?
                .to_owned(),
        ),
        _ => None,
    };
    if generation.is_some() {
        super::rust16::pin_clock(&ctx.root)?;
    }
    let parent = args.text("parent");
    let kind = args.text("kind");
    let event_on = args.text("event_on");
    let focus = args.text("focus");
    let window_before = args.text("window_before").map(str::trim);
    let window_days = args.text("window_days");
    // A meeting title is private text.
    let show_title = window_before.is_some() && ctx.business_visibility()?;
    let link = args.list("link");
    let unlink = args.list("unlink");
    if ![parent, kind, event_on]
        .into_iter()
        .flatten()
        .chain(link.iter().map(String::as_str))
        .chain(unlink.iter().map(String::as_str))
        .all(printable)
    {
        return None;
    }
    let event_on = match event_on {
        None => None,
        Some("none") => Some(Ok(String::new())),
        Some(value) => Some(match prep_event_day(value) {
            Some(day) => Ok(day),
            None => Err(event_day_refusal(value)?),
        }),
    };
    let name = printable_name(args)?;
    let title = args.text("title");
    let group = args.text("group");
    let goal = args.text("goal");
    if [title, group, goal]
        .iter()
        .flatten()
        .any(|text| !typed_line(text))
    {
        return None;
    }
    project_write(ctx, |store| {
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let record = record_mut(&mut every, name)?;
        for (value, key, limit) in [
            (title, "title", 200),
            (group, "group", 60),
            (goal, "goal", 200),
        ] {
            let Some(value) = value else { continue };
            let stored = if value == "none" {
                String::new()
            } else {
                match label(value, key, limit)? {
                    Ok(text) => text,
                    Err(message) => return Some(Change::Error(message)),
                }
            };
            put_opt(record, key, &stored);
        }
        if let Some(value) = parent {
            put_opt(
                record,
                "parent",
                if value == "none" { "" } else { value.trim() },
            );
        }
        let mut links = match get(record, "links") {
            Some(Canon::List(items)) => items
                .iter()
                .map(|item| match item {
                    Canon::Str(link) if printable(link) => Some(link.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?,
            Some(value) if !truthy(value) => Vec::new(),
            None => Vec::new(),
            _ => return None,
        };
        for value in unlink {
            let Some(index) = links.iter().position(|link| link == value) else {
                let have = if links.is_empty() {
                    "no links".into()
                } else {
                    links.join(", ")
                };
                return Some(Change::Error(format!(
                    "the project does not link to {value} (have: {have})"
                )));
            };
            links.remove(index);
        }
        for value in link {
            if !links.contains(value) {
                links.push(value.clone());
            }
        }
        if links.is_empty() {
            pop(record, "links");
        } else {
            put(
                record,
                "links",
                Canon::List(links.into_iter().map(Canon::Str).collect()),
            );
        }
        if let Some(value) = kind {
            let stored = match value {
                "none" => "",
                "prep" => value,
                _ => {
                    return Some(Change::Error(format!(
                        "unknown project kind {value}; use prep (or none to clear it)"
                    )))
                }
            };
            put_opt(record, "kind", stored);
        }
        if let Some(value) = focus {
            let stored = match value {
                "none" => "",
                "focus" | "background" => value,
                _ => {
                    return Some(Change::Error(format!(
                        "unknown project level {}; use focus or background (or none to clear it)",
                        value.escape_debug()
                    )))
                }
            };
            put_opt(record, "focus", stored);
        }
        let days = match window_days.map(|text| text.parse::<i64>()) {
            None => None,
            Some(Ok(days)) if (0..=20).contains(&days) => Some(days),
            Some(_) => {
                return Some(Change::Error(
                    "--window-days takes a number of workdays from 0 to 20".into(),
                ))
            }
        };
        if let Some(title) = window_before {
            if title == "none" {
                pop(record, "window_before");
                pop(record, "window_days");
            } else {
                put_opt(record, "window_before", title);
            }
        }
        if let Some(days) = days {
            if get(record, "window_before").is_none() {
                return Some(Change::Error(
                    "--window-days needs a meeting: add --window-before <title text>".into(),
                ));
            }
            put(record, "window_days", Canon::Int(days.into()));
        }
        match &event_on {
            Some(Ok(value)) => put_opt(record, "event_on", value),
            Some(Err(message)) => return Some(Change::Error(message.clone())),
            None => {}
        }
        let prep = matches!(get(record, "kind"), Some(Canon::Str(kind)) if kind == "prep");
        if get(record, "event_on").is_some_and(truthy) && !prep {
            return Some(Change::Error(
                "only a prep project has an event day (fix: add --kind prep)".into(),
            ));
        }
        if let Some(quiet) = quiet {
            let previous = shown_text(record, "quiet_until")?;
            if quiet == "none" {
                if !previous.is_empty() {
                    put(record, "quiet_resumed", Canon::Bool(true));
                }
                pop(record, "quiet_until");
            } else {
                let Some(generation) = &generation else {
                    return Some(Change::Error(
                        "quiet until must be a date like 2026-11-03, or none".into(),
                    ));
                };
                let saved = super::rust16::iso_date(&previous);
                if !previous.is_empty() && saved.is_none() {
                    return Some(Change::Error(
                        "saved quiet date is invalid; set it again with --quiet-until".into(),
                    ));
                }
                let today = careerbrew_teacher::now_local(&ctx.root)
                    .date_naive()
                    .to_string();
                if saved.is_none_or(|day| day <= today) {
                    put(record, "quiet_generation", Canon::Str(generation.clone()));
                }
                pop(record, "quiet_resumed");
                put_opt(record, "quiet_until", quiet);
            }
        }
        let shown = |key: &str| -> Option<String> {
            match get(record, key) {
                None => Some("none".into()),
                Some(value) if !truthy(value) => Some("none".into()),
                Some(Canon::Str(text)) if printable(text) => Some(text.clone()),
                Some(_) => None,
            }
        };
        let parent = shown("parent")?;
        // The owner types a group in any language.
        let group = match get(record, "group") {
            Some(Canon::Str(text)) if !text.is_empty() && typed_line(text) => text.clone(),
            _ => shown("group")?,
        };
        let links = match get(record, "links") {
            Some(Canon::List(items)) => items
                .iter()
                .map(|item| match item {
                    Canon::Str(link) if printable(link) => Some(link.as_str()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?
                .join(", "),
            _ => String::new(),
        };
        let links = if links.is_empty() {
            "none".into()
        } else {
            links
        };
        let mut more = String::new();
        if focus.is_some() {
            more.push_str(&format!(", level {}", shown("focus")?));
        }
        if window_before.is_some() || window_days.is_some() {
            match get(record, "window_before") {
                Some(Canon::Str(title)) if show_title && typed_line(title) => {
                    more.push_str(&format!(", window before \"{title}\""));
                }
                Some(_) => more.push_str(", meeting window set"),
                None => more.push_str(", no meeting window"),
            }
        }
        let errors = graph_messages(&every)?;
        if !errors.is_empty() {
            return Some(Change::Error(errors.join("; ")));
        }
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: format!(
                "{name}: parent {parent}, links {links}, group {group}{more}{}\n",
                quiet
                    .filter(|_| generation.is_some())
                    .map(|day| format!(", quiet until {day}"))
                    .unwrap_or_default()
            ),
            event: Some(vec![("action", quoted("set")), ("status", quoted("ok"))]),
        })
    })
}

// ---------- work project explain ----------

/// `projects.valid_name`: the shape of every project name `add` accepts.
fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 40
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `explain.scaffold` for a project with no source: the headings only.
fn scaffold_text(name: &str, short: bool, deep: bool, locators: &[String]) -> String {
    use careerbrew_learn::explain::{DEEP, FULL, SHORT};
    let headings = if short {
        SHORT
    } else if deep {
        DEEP
    } else {
        FULL
    };
    let mut lines = vec![
        format!("# {name}: explained"),
        String::new(),
        format!("<!-- reading list from `careerbrew work project show {name}`: re-read each source now and record the date or sha -->"),
        String::new(),
    ];
    for heading in headings {
        lines.extend([
            format!("## {heading}"),
            String::new(),
            "- TODO".into(),
            String::new(),
        ]);
    }
    lines.truncate(lines.len() - 2);
    lines.push("| Id | Kind | Locator | Read |".into());
    lines.push("|---|---|---|---|".into());
    for (index, locator) in locators.iter().enumerate() {
        lines.push(format!("| S{} | primary | {locator} | TODO |", index + 1));
    }
    lines.join("\n") + "\n"
}

#[derive(Clone, Copy)]
enum Document {
    Explain { short: bool, deep: bool },
    Prd(Option<f64>),
}

impl Document {
    fn command(self) -> &'static str {
        match self {
            Self::Explain { .. } => "explain",
            Self::Prd(_) => "prd",
        }
    }
}

fn project_explain(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = printable_name(args)?;
    let (short, deep) = (args.flag("short"), args.flag("deep"));
    if short && deep {
        return None;
    }
    let doc = Document::Explain { short, deep };
    match args.text("check") {
        Some(check) if !check.is_empty() => check_document(ctx, check, doc),
        _ => project_outline(ctx, name, doc),
    }
}

/// Python uses the store for documents in the data root and plain text elsewhere.
fn check_document(ctx: &Ctx, check: &str, doc: Document) -> Option<Outcome> {
    let command = doc.command();
    // The path is read and never printed: any spelling will do.
    let file = Path::new(check);
    if !std::fs::metadata(file).ok()?.is_file() {
        return None;
    }
    let real = std::fs::canonicalize(file).ok()?;
    let root = std::fs::canonicalize(&ctx.root).ok()?;
    let text = if real.starts_with(&root) {
        let inside = real.strip_prefix(&root).ok()?;
        if matches!(doc, Document::Prd(_)) && root.join(file.strip_prefix(&ctx.root).ok()?) != real
        {
            return None;
        }
        vault_context()?
            .store()
            .read_text_nofollow(&ctx.root.join(inside), false)
            .ok()?
    } else {
        std::fs::read_to_string(real).ok()?
    };
    // Python splitlines and strip recognize more separators than Rust.
    if !text.split(['\n', '\t']).all(typed_line) {
        return None;
    }
    let problems = match doc {
        Document::Explain { short, deep } => {
            careerbrew_learn::explain::check(&text, short, deep, &ctx.say_terms()?)
        }
        Document::Prd(_) => careerbrew_learn::prd::check_with_terms(&text, &ctx.say_terms()?),
    };
    if !problems.iter().all(|p| typed_line(p)) {
        return None;
    }
    let mut out = String::new();
    for problem in &problems {
        out.push_str(&format!("problem: {problem}\n"));
    }
    if problems.is_empty() {
        out.push_str(&format!("{command} check: pass\n"));
    } else {
        out.push_str(&format!("{command} check: {} problem(s)\n", problems.len()));
    }
    let status = if problems.is_empty() { "ok" } else { "fail" };
    emit_json(
        ctx,
        &format!("work.{command}"),
        &[
            ("problems", problems.len().to_string()),
            ("status", quoted(status)),
        ],
    );
    said(out, i32::from(!problems.is_empty()))
}

/// Keep unchecked sources first, then older sources. Reference rows come last.
/// The stable sort preserves the saved order when rounded ages tie.
fn outline_locators(sources: &[Canon], settings: &Pairs, ctx: &Ctx) -> Option<Vec<String>> {
    if !sources.is_empty() && ctx.plugins_present() {
        return None;
    }
    // One reading for all sources, so equal dates give equal ages.
    let now = now_utc_secs(settings);
    let mut rows = Vec::new();
    for source in sources {
        let (_, locator) = super::rust28absorb::kind_ref(source)?;
        if !typed_line(locator) {
            return None;
        }
        let fields = plain_map(source)?;
        let reference = match get(fields, "reference") {
            Some(Canon::Bool(value)) => *value,
            None | Some(Canon::Null) => !super::rust28absorb::no_reader(locator)?.is_empty(),
            _ => return None,
        };
        let age = match get(fields, "checked_at") {
            None | Some(Canon::Null) => None,
            Some(Canon::Str(at)) if at.is_empty() => None,
            Some(Canon::Str(at)) => {
                let elapsed = now?.checked_sub(stamp_secs(at)?)?;
                Some(careerbrew_projects::python_round(
                    elapsed as f64 / 86400.0,
                    1,
                ))
            }
            _ => return None,
        };
        rows.push((reference, age, locator));
    }
    rows.sort_by(|(a_ref, a_age, _), (b_ref, b_age, _)| {
        a_ref.cmp(b_ref).then_with(|| match (a_age, b_age) {
            (Some(a), Some(b)) => b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal),
            _ => a_age.is_some().cmp(&b_age.is_some()),
        })
    });
    Some(
        rows.into_iter()
            .map(|(_, _, locator)| locator.to_owned())
            .collect(),
    )
}

/// True when `old` is an outline of any depth with nothing filled in. A
/// number in the plan slot is the person's text.
fn untouched(old: &str, name: &str, doc: Document, locators: &[String]) -> bool {
    match doc {
        Document::Explain { .. } => [(false, false), (true, false), (false, true)]
            .iter()
            .any(|&(short, deep)| old == scaffold_text(name, short, deep, locators)),
        Document::Prd(_) => old == careerbrew_learn::prd::outline(name, None, locators.to_vec()),
    }
}

fn project_outline(ctx: &Ctx, name: &str, doc: Document) -> Option<Outcome> {
    if !printable(name) {
        return writer_error(ctx, |every| unknown_text(every, name)?);
    }
    if !valid_name(name) {
        return None;
    }
    printed_root(ctx)?;
    let command = doc.command();
    let vault = vault_context()?;
    let store = vault.store();
    let settings = read_map(&store, &ctx.root.join("settings.yaml"))?;
    if !clock_safe(&settings) {
        return None;
    }
    for dir in ["out", "work"] {
        let path = ctx.root.join(dir);
        if !(path.is_dir() || absent(&path)) {
            return None;
        }
    }
    let every = load_projects(&store, &ctx.root)?;
    if let Some(message) = unknown_text(&every, name)? {
        if !printable(&message) {
            return None;
        }
        make_dirs(&ctx.root, &["out"])?;
        make_dirs(&ctx.root, &["work"])?;
        return project_error(ctx, &message);
    }
    // `projects.show`: every field it reads must read as Python reads it.
    let record = plain_map(&every.iter().find(|(n, _)| n == name)?.1)?;
    let Canon::List(sources) = get(record, "sources")? else {
        return None;
    };
    let locators = outline_locators(sources, &settings, ctx)?;
    if !matches!(get(record, "tasks"), Some(Canon::List(items)) if items.iter().all(|t| matches!(t, Canon::Str(_))))
    {
        return None;
    }
    if !matches!(get(record, "stale_after_days"), None | Some(Canon::Int(_))) {
        return None;
    }
    if matches!(get(record, "kind"), Some(Canon::Str(kind)) if kind == "prep") {
        return None;
    }
    for (_, other) in &every {
        let pairs = plain_map(other)?;
        match get(pairs, "links") {
            None | Some(Canon::List(_) | Canon::Str(_)) => {}
            Some(value) if !truthy(value) => {}
            Some(_) => return None,
        }
    }
    task_ids(&store, &ctx.root)?;
    let out = ctx.root.join("out").join(format!("{command}-{name}.md"));
    if ctx.root.join("out").is_symlink()
        || !(absent(&out) || out.symlink_metadata().ok()?.is_file())
    {
        return None;
    }
    let (text, depth) = match doc {
        Document::Explain { short, deep } => {
            let depth = if short {
                " --short"
            } else if deep {
                " --deep"
            } else {
                ""
            };
            (scaffold_text(name, short, deep, &locators), depth)
        }
        Document::Prd(slot) => (
            careerbrew_learn::prd::outline(name, slot, locators.clone()),
            "",
        ),
    };
    make_dirs(&ctx.root, &["out"])?;
    let shown = super::pathlib_str(&out.to_string_lossy());
    let check = format!("careerbrew work project {command} {name} --check {shown}{depth}");
    // The person fills this file in: only an untouched outline is replaced.
    if !absent(&out) {
        let old = store.read_text(&out, None, false).ok().flatten();
        if !old.is_some_and(|old| old == text || untouched(&old, name, doc, &locators)) {
            let kept = format!("kept {shown}: it holds your text; for a new outline, move it away and run this again. Check it: {check}\n");
            return said(kept, 0);
        }
    }
    if store.write_text(&out, &text).is_err() {
        return cli_error(
            ctx,
            &format!("work.{command}"),
            "oserror",
            "could not confirm the outline write; check the output file before retrying",
        );
    }
    emit_json(
        ctx,
        &format!("work.{command}"),
        &[("problems", "-1".into()), ("status", quoted("ok"))],
    );
    said(
        format!("wrote {shown}: fill it from the sources, then: {check}\n"),
        0,
    )
}

// ---------- checklist ----------

/// The text field `key` of a view object.
fn view_text<'a>(fields: &'a [(String, J)], key: &str) -> Option<&'a str> {
    match view_field(fields, key)? {
        J::Str(text) => Some(text.as_str()),
        _ => None,
    }
}

fn view_field<'a>(fields: &'a [(String, J)], key: &str) -> Option<&'a J> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `cmd_checklist`: `checklist.build()` printed as lines. The facts come
/// from the native web view of `/api/checklist` (rust-29d), which reads
/// the work tools, watcher, task, goal and inbox files as Python does and
/// counts each installed plugin's evidence sources too. It returns None
/// (Python runs the command) for any shape it reads another way or a
/// folder it cannot make.
fn checklist(ctx: &Ctx) -> Option<Outcome> {
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    // `goals.load` reads `calendar.now()`.
    let settings = read_map(&vault.store(), &ctx.root.join("settings.yaml"))?;
    if !clock_safe(&settings) {
        return None;
    }
    let J::Obj(view) = careerbrew_web::work_views::get(&vault, "/api/checklist")?.ok()? else {
        return None;
    };
    let (Some(J::Int(done)), Some(J::Int(total)), Some(J::Bool(hidden)), Some(J::Bool(show))) = (
        view_field(&view, "done"),
        view_field(&view, "total"),
        view_field(&view, "hidden"),
        view_field(&view, "show"),
    ) else {
        return None;
    };
    let Some(J::List(steps)) = view_field(&view, "steps") else {
        return None;
    };
    let mut out = format!(
        "getting started: {done} of {total} done{}\n",
        if *hidden {
            " (hidden on Dashboard: first_run_checklist is false)"
        } else {
            ""
        }
    );
    for step in steps {
        let J::Obj(step) = step else { return None };
        let title = view_text(step, "title")?;
        match view_field(step, "done")? {
            J::Bool(true) => out.push_str(&format!("[x] {title}\n")),
            J::Bool(false) => {
                let (command, view, why) = (
                    view_text(step, "command")?,
                    view_text(step, "view")?,
                    view_text(step, "why")?,
                );
                let view = view.strip_prefix("#/").unwrap_or(view);
                out.push_str(&format!(
                    "[ ] {title}: {command} (or {view} in the web app); {why}\n"
                ));
            }
            _ => return None,
        }
    }
    if *show {
        out.push_str("hide it on Dashboard: careerbrew config set first_run_checklist false\n");
    }
    said(out, 0)
}

// ---------- time baseline (shared settings writer in rust05) ----------

fn time_baseline(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let action = args.text("action")?;
    let raw = args.text("minutes")?;
    // `int()` reads any decimal digit; an error echoes the text.
    if !printable(action) || (!raw.is_ascii() && !super::unowned::utf8_stdout()) {
        return None;
    }
    let key = format!("time_baseline_{action}");
    let vault = vault_context()?;
    let store = vault.store();
    // Python validates before it takes the lock or reads the file.
    let value = match set_plan(&key, raw)? {
        SetPlan::Raised("ValueError", message) => {
            return cli_error(ctx, "time.baseline", "valueerror", &message)
        }
        SetPlan::Raised(..) => return None,
        SetPlan::Write(value) => value,
    };
    let Canon::Int(minutes) = &value else {
        return None;
    };
    let minutes = minutes.to_string();
    let line = if minutes == "0" {
        format!("baseline {action}: back to the labeled estimate\n")
    } else {
        format!("baseline {action}: {minutes} min (measured)\n")
    };
    if let Err(message) = careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let saved = edit_setting_checked(&ctx.root, &store, None, &key, Some(value.clone()))?;
    // The receipt of a write can fail after the file changed: a failed save
    // is checked on disk and never goes to Python, which would save again.
    let committed = || {
        editable_settings(&ctx.root, &store).is_some_and(|items| {
            items.iter().any(|(name, stored)| {
                matches!(name, Canon::Str(name) if *name == key) && *stored == value
            })
        })
    };
    if saved.is_err() && !committed() {
        return cli_error(
            ctx,
            "time.baseline",
            "oserror",
            super::rust05::SETTING_RETRY,
        );
    }
    emit(ctx, "config.set", &[("status", "ok")]);
    said(line, 0)
}

/// The stored settings, when they are a map of distinct string keys.
fn stored_settings(store: &Store) -> Option<Canon> {
    let data = careerbrew_vault::settings::read_settings(store).ok()?;
    plain_map(&data)?;
    Some(data)
}

// ---------- metrics time-saved ----------

/// What each run's `minutes_spent` measured (`cli.TIME_SOURCE`).
fn time_source(time: &str) -> Option<&'static str> {
    Some(match time {
        "web" => "your time to copy, send, or accept in the web app",
        "cli" => "CLI run time, an upper bound of time saved",
        "web+cli" => "web app time, and CLI run time for CLI runs",
        _ => return None,
    })
}

/// An int that converts to a float exactly (|n| < 2^53).
fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

/// A plain decimal (`-12`, `7.5`): Python's `float()` and Rust's parser
/// read it the same way.
fn plain_decimal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (whole, frac) = match body.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (body, None),
    };
    let digits = |part: &str| {
        !part.is_empty() && part.len() <= 15 && part.bytes().all(|b| b.is_ascii_digit())
    };
    digits(whole) && frac.is_none_or(digits)
}

/// A `time_baseline_*` value `time_saved.baseline` reads the same way here
/// (`float(value)` when truthy).
fn baseline_ok(value: Option<&Canon>) -> bool {
    let minutes = match value {
        None | Some(Canon::Null | Canon::Bool(_)) => return true,
        Some(int @ Canon::Int(_)) => match small_int(int) {
            Some(n) => n as f64,
            None => return false,
        },
        Some(Canon::Float(f)) if f.is_finite() => *f,
        Some(Canon::Str(text)) if text.is_empty() => return true,
        Some(Canon::Str(text)) if plain_decimal(text) => match text.parse::<f64>() {
            Ok(f) => f,
            Err(_) => return false,
        },
        Some(_) => return false,
    };
    minutes.is_finite()
}

fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// `%Y-%m-%dT%H:%M:%SZ` with zero-padded fields and a real date and time:
/// the only stamps `strptime` and the native reader both read the same way.
fn utc_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return false;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[range];
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        num(0..4),
        num(5..7),
        num(8..10),
        num(11..13),
        num(14..16),
        num(17..19),
    ) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => return false,
    };
    (1971..=9000).contains(&year)
        && (1..=days).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
}

/// True when a value holds NaN or an infinity: serde skips such a row and
/// Python counts it.
fn nonfinite_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => !f.is_finite(),
        Canon::List(items) => items.iter().any(nonfinite_inside),
        Canon::Map(pairs) => pairs
            .iter()
            .any(|(k, v)| nonfinite_inside(k) || nonfinite_inside(v)),
        _ => false,
    }
}

/// One `cli.run` or `web.timing` line of the event log, in a shape
/// `time_saved._runs` and the native reader read the same way.
fn timed_row_ok(line: &str) -> bool {
    let Ok(row) = careerbrew_vault::json_yaml::json_read(line) else {
        return false;
    };
    let Some(pairs) = plain_map(&row) else {
        return false;
    };
    if nonfinite_inside(&row) {
        return false;
    }
    let event = match get(pairs, "event") {
        Some(Canon::Str(event)) => event.as_str(),
        _ => return true,
    };
    if event != "cli.run" && event != "web.timing" {
        return true;
    }
    // `in ACTIONS` raises on a list or a map.
    for key in ["saves", "step"] {
        if matches!(get(pairs, key), Some(Canon::List(_) | Canon::Map(_))) {
            return false;
        }
    }
    for key in ["ms", "seconds"] {
        if let Some(int @ Canon::Int(_)) = get(pairs, key) {
            if small_int(int).is_none() {
                return false;
            }
        }
    }
    matches!(get(pairs, "ts"), Some(Canon::Str(ts)) if utc_stamp(ts))
}

/// The event log, when Python's `read_text().splitlines()` and the native
/// reader split it into the same lines and every timed row is safe.
fn event_log_ok(log: &Path) -> Option<()> {
    let meta = match std::fs::symlink_metadata(log) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(()),
        Err(_) => return None,
    };
    if !meta.is_file() {
        return None;
    }
    let text = String::from_utf8(std::fs::read(log).ok()?).ok()?;
    if text.contains([
        '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        return None;
    }
    for line in text.split('\n') {
        let timed = line.contains("\"cli.run\"") || line.contains("\"web.timing\"");
        if timed && !timed_row_ok(line) {
            return None;
        }
    }
    Some(())
}

fn negative_zero_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => *f == 0.0 && f.is_sign_negative(),
        Canon::List(items) => items.iter().any(negative_zero_inside),
        Canon::Map(pairs) => pairs.iter().any(|(_, v)| negative_zero_inside(v)),
        _ => false,
    }
}

fn as_f64(value: &Canon) -> Option<f64> {
    match value {
        Canon::Float(f) => Some(*f),
        int @ Canon::Int(_) => small_int(int).map(|n| n as f64),
        _ => None,
    }
}

fn int_of(value: Option<&Canon>) -> Option<i64> {
    small_int(value?)
}

/// `str()` of an int or a float, as an f-string prints it.
fn py_number(value: &Canon) -> Option<String> {
    match value {
        Canon::Float(f) => Some(careerbrew_reports::py_repr(*f)),
        int @ Canon::Int(_) => small_int(int).map(|n| n.to_string()),
        _ => None,
    }
}

/// `json.dumps(indent=2)` text as `indent=1`: halve each line's indent
/// (JSON strings never hold a raw newline).
fn indent_one(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let body = line.trim_start_matches(' ');
        let pad = line.len() - body.len();
        out.push_str(&" ".repeat(pad / 2));
        out.push_str(body);
    }
    out
}

/// Printable ASCII lines only.
fn printable_lines(text: &str) -> bool {
    text.split('\n').all(printable)
}

/// The text lines `cmd_metrics_time_saved` prints, or None on any shape it
/// does not expect.
fn time_saved_text(data: &Pairs, path: &str) -> Option<String> {
    let mut out = String::new();
    let Some(Canon::List(weeks)) = get(data, "weeks") else {
        return None;
    };
    for week in weeks {
        let week = plain_map(week)?;
        let Some(Canon::Str(name)) = get(week, "week") else {
            return None;
        };
        let saved = as_f64(get(week, "minutes_saved")?)?;
        let runs = int_of(get(week, "runs"))?;
        out.push_str(&format!("{name}  {saved:>7.1} min saved  {runs} run(s)\n"));
        for (action, cell) in plain_map(get(week, "actions")?)? {
            let Canon::Str(action) = action else {
                return None;
            };
            let cell = plain_map(cell)?;
            let runs = int_of(get(cell, "runs"))?;
            if runs == 0 {
                continue;
            }
            let spent = as_f64(get(cell, "minutes_spent")?)?;
            let Some(Canon::Str(time)) = get(cell, "time") else {
                return None;
            };
            out.push_str(&format!(
                "  {action:<10} {runs} run(s)  {spent:.1} min spent ({})\n",
                time_source(time)?
            ));
        }
    }
    let baselines = plain_map(get(data, "baselines")?)?;
    // Python's dict keeps `ACTIONS` order; the value here is sorted.
    for (action, _, _) in careerbrew_reports::time_saved::ACTIONS {
        let row = plain_map(get(baselines, action)?)?;
        let minutes = as_f64(get(row, "minutes")?)?;
        let Some(Canon::Str(kind)) = get(row, "kind") else {
            return None;
        };
        out.push_str(&format!(
            "baseline  {action:<10} {minutes:>5.0} min  ({kind})\n"
        ));
    }
    out.push_str(&format!(
        "time-saved: {} min over {} run(s); {}/{} baselines measured; wrote {path}\n",
        py_number(get(data, "minutes_saved_total")?)?,
        int_of(get(data, "runs_total"))?,
        int_of(get(data, "measured_baselines"))?,
        baselines.len(),
    ));
    // The path may hold letters outside ASCII; the counted lines may not.
    (typed_line(path) && printable_lines(&out.replace(path, ""))).then_some(out)
}

fn time_saved(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Python prints the root as `pathlib` spells it.
    let root = super::pathlib_str(ctx.root.to_str()?);
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let settings = careerbrew_vault::settings::read_settings(&store).ok()?;
    let settings = plain_map(&settings)?;
    for (action, _, _) in careerbrew_reports::time_saved::ACTIONS {
        if !baseline_ok(get(settings, &format!("time_baseline_{action}"))) {
            return None;
        }
    }
    let log = ctx.root.join("logs").join("events.jsonl");
    event_log_ok(&log)?;
    let value = careerbrew_reports::time_saved::compute(&log).ok()?;
    let data = careerbrew_reports::canon(&value);
    if negative_zero_inside(&data) || nonfinite_inside(&data) {
        return None;
    }
    let pairs = plain_map(&data)?;
    let file_text = careerbrew_vault::json_yaml::json_write(&data).ok()?;
    let path = ctx.root.join("out").join("time-saved.json");
    let stdout = if args.flag("json") {
        let mut text = indent_one(&file_text);
        text.push('\n');
        text
    } else {
        time_saved_text(pairs, &format!("{root}/out/time-saved.json"))?
    };
    // `out/` is plaintext by design; an old sealed file would need the key.
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {
            let raw = std::fs::read(&path).ok()?;
            if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
                return None;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    make_dirs(&ctx.root, &["out"])?;
    store.write_text_if_changed(&path, &file_text).ok()?;
    said(stdout, 0)
}

// ---------- cards publish ----------

/// `machine.guard("cards")`: a corporate role (or a machine file Python
/// could read another way) refuses here, and Python prints its error.
/// Copied from `rust20`'s `Files::personal`.
fn personal_role(store: &Store, root: &Path) -> Option<()> {
    let info = store
        .read_yaml(&root.join("machine.yaml"), Canon::Null, false)
        .ok()?;
    let role = match &info {
        Canon::Null => None,
        Canon::List(items) if items.is_empty() => None,
        data => get(plain_map(data)?, "role"),
    };
    match role {
        Some(Canon::Str(role)) if role == "corporate" => None,
        Some(Canon::Str(_)) | None => Some(()),
        Some(_) => None,
    }
}

/// The repository whose `knowledge/` and `prompts/` Python reads (copied
/// from `rust20`).
fn cards_repo() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => careerbrew_vault::checkout::program().canonicalize().ok(),
    }
}

/// `public.cards_dir()` (copied from `rust20`).
fn cards_dir() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_PUBLIC_CARDS") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Ok(_) | Err(std::env::VarError::NotPresent) => Some(cards_repo()?.join("knowledge/cards")),
        Err(_) => None,
    }
}

/// `sorted(folder.glob("*.yaml")) if folder.is_dir() else []`, or None for
/// a hidden name, a non-file or a name that is not UTF-8 (from `rust20`).
fn deck_files(folder: &Path) -> Option<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.to_ascii_lowercase().ends_with(".yaml") {
            continue;
        }
        if !name.ends_with(".yaml") || name.starts_with('.') || !entry.path().is_file() {
            return None;
        }
        names.push(name);
    }
    names.sort();
    Some(names.into_iter().map(|name| folder.join(name)).collect())
}

/// A repo file Python reads with `Path.read_text` (universal newlines, so a
/// `\r` goes to Python) and a safe YAML load.
fn repo_yaml(path: &Path) -> Option<Canon> {
    let raw = std::fs::read(path).ok()?;
    if raw.starts_with(careerbrew_vault::MAGIC) {
        return None;
    }
    let text = String::from_utf8(raw).ok()?;
    if text.contains('\r') {
        return None;
    }
    careerbrew_vault::json_yaml::yaml_read(&text).ok()
}

/// `(data or {}).get("cards", [])` where each card must be a map: None
/// when Python would crash or read it differently.
fn card_rows(data: &Canon) -> Option<Vec<Pairs>> {
    if !truthy(data) {
        return Some(Vec::new());
    }
    match get(plain_map(data)?, "cards") {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items.iter().map(|c| plain_map(c).cloned()).collect(),
        Some(_) => None,
    }
}

/// Text with no control character but a tab or a line end: `strip`, `split`
/// and `len` read it the same way in both languages.
fn card_text(text: &str) -> bool {
    text.chars()
        .all(|c| !c.is_control() || matches!(c, '\n' | '\t'))
}

/// `str(r.get(key) or "")` for a text, null or absent field; None for any
/// other value (its `str()` is not ported).
fn row_text(row: &Pairs, key: &str) -> Option<String> {
    match get(row, key) {
        None | Some(Canon::Null) => Some(String::new()),
        Some(Canon::Str(text)) if card_text(text) => Some(text.clone()),
        Some(Canon::Int(number)) => Some(number.to_string()),
        Some(_) => None,
    }
}

/// `bool(r.get(key))` for a bool, null or absent field.
fn row_flag(row: &Pairs, key: &str) -> Option<bool> {
    match get(row, key) {
        None | Some(Canon::Null) => Some(false),
        Some(Canon::Bool(flag)) => Some(*flag),
        Some(_) => None,
    }
}

/// The rows `cards publish` reads (a list, or a map's `cards`), or
/// `Err(class)` when Python raises that exception on the shape. None for a
/// merge key, which this reader would keep as a plain key.
fn publish_rows(text: &str) -> Option<Result<Vec<Pairs>, &'static str>> {
    let data = careerbrew_vault::json_yaml::yaml_read(text).ok()?;
    let rows = match &data {
        value if !truthy(value) => return Some(Ok(Vec::new())),
        Canon::Map(_) => match get(plain_map(&data)?, "cards") {
            None => return Some(Ok(Vec::new())),
            Some(value) => value,
        },
        value => value,
    };
    let items = match rows {
        Canon::List(items) => items,
        // `enumerate` takes no number; a text yields characters, which have
        // no `.get`.
        Canon::Null | Canon::Bool(_) | Canon::Int(_) | Canon::Float(_) => {
            return Some(Err("typeerror"))
        }
        Canon::Str(s) if !s.is_empty() => return Some(Err("attributeerror")),
        _ => return None,
    };
    if items
        .first()
        .is_some_and(|row| !matches!(row, Canon::Map(_)))
    {
        return Some(Err("attributeerror"));
    }
    items
        .iter()
        .map(|row| {
            plain_map(row)
                .filter(|row| get(row, "<<").is_none())
                .cloned()
        })
        .collect::<Option<Vec<_>>>()
        .map(Ok)
}

/// The fields `publish` reads have the types its text conversion matches.
fn plain_rows(rows: &[Pairs]) -> Option<()> {
    for row in rows {
        row_text(row, "source_id")?;
        if row_flag(row, "skip")? {
            row_text(row, "reason")?;
            continue;
        }
        for key in ["question", "rewrite", "answer", "topic", "explanation"] {
            row_text(row, key)?;
        }
        row_flag(row, "private")?;
        match get(row, "tags") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(tags)) if tags.iter().all(|t| matches!(t, Canon::Str(_))) => {}
            Some(_) => return None,
        }
    }
    Some(())
}

/// The key order of a card `publish` writes.
const CARD_KEYS: [&str; 11] = [
    "id",
    "question",
    "answer",
    "topic",
    "tags",
    "explanation",
    "match",
    "prompt",
    "explainer",
    // The card-refresh date.
    "refreshed",
    "sources",
];

/// One page a card names, in the order the writer keeps: `checked`, then `url`.
fn source_row(row: &Canon) -> bool {
    let Canon::Map(pairs) = row else {
        return false;
    };
    matches!(
        pairs.as_slice(),
        [(Canon::Str(day), Canon::Str(_)), (Canon::Str(url), Canon::Str(_))]
            if day == "checked" && url == "url"
    )
}

/// True when the Rust writer keeps every card of the deck as Python does:
/// only the known keys, in their order, with text values.
fn deck_writable(dir: &Path) -> Option<bool> {
    for path in deck_files(dir)? {
        for card in card_rows(&repo_yaml(&path)?)? {
            let mut next = 0;
            for (key, value) in &card {
                let Canon::Str(key) = key else {
                    return Some(false);
                };
                let Some(at) = CARD_KEYS[next..].iter().position(|known| known == key) else {
                    return Some(false);
                };
                next += at + 1;
                let texts = match value {
                    Canon::Str(_) => true,
                    Canon::List(items) if key == "sources" => items.iter().all(source_row),
                    Canon::List(items) => items.iter().all(|i| matches!(i, Canon::Str(_))),
                    _ => false,
                };
                if !texts {
                    return Some(false);
                }
            }
            if !matches!(
                (get(&card, "id"), get(&card, "question")),
                (Some(Canon::Str(_)), Some(Canon::Str(_)))
            ) {
                return Some(false);
            }
        }
    }
    Some(true)
}

/// `public.publish`: the deck, the private explanations and the skips, then
/// the input goes and the event row is written. Every refusal comes before the
/// first write.
fn publish_write(
    args: &Parsed,
    ctx: &Ctx,
    store: &Store,
    rows: &[Pairs],
    file: &str,
) -> Option<Outcome> {
    let repo = cards_repo()?;
    let dir = cards_dir()?;
    // The store would seal a deck under the data root; Python writes it plain.
    if dir.starts_with(&ctx.root) || !deck_writable(&dir)? {
        return None;
    }
    let values: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| careerbrew_setup::value::from_canon(&Canon::Map(row.clone())))
        .collect();
    let dry_run = args.flag("dry_run");
    let publish = |dry| careerbrew_tutor::public::publish(&ctx.root, &dir, &repo, &values, dry);
    // The check first: it writes nothing.
    let result = match publish(true) {
        Ok(result) => result,
        Err(error) if error.class == "PublishError" => {
            args.accept(&["keep"]); // Nothing is published.
            make_dirs(&ctx.root, &["tutor"])?;
            return said(format!("{}\n", error.message), 1);
        }
        Err(_) => return None,
    };
    make_dirs(&ctx.root, &["tutor"])?;
    if dry_run {
        args.accept(&["keep"]); // Nothing is published.
        let count = |key: &str| result[key].as_u64().unwrap_or_default();
        return said(
            format!(
                "dry run: {} public card(s) and {} private explanation(s) pass the bar, {} marked personal; nothing written\n",
                count("published"),
                count("private"),
                count("skipped")
            ),
            0,
        );
    }
    store.prepare_write_key().ok()?;
    let result = publish(false).ok()?;
    let count = |key: &str| result[key].as_u64().unwrap_or_default();
    if !args.flag("keep") {
        let _ = std::fs::remove_file(file);
    }
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "cards.publish",
        vec![
            ("status", Canon::Str("ok".into())),
            ("items", Canon::Int(count("published").into())),
        ],
    );
    said(
        format!(
            "published {} card(s), skipped {} as personal, {} private explanation(s) saved; public deck: {} card(s) in knowledge/cards/\n",
            count("published"),
            count("skipped"),
            count("private"),
            count("total")
        ),
        0,
    )
}

/// `cards publish`: `--dry-run`, a card that fails the bar (`PublishError`,
/// exit 1), and a publish of public cards and skips.
fn cards_publish(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let file = args.text("file")?;
    if file.is_empty() {
        return None;
    }
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    personal_role(&store, &ctx.root)?;
    // `store.read_text(src) or ""`: a missing file reads as no rows.
    let text = match std::fs::symlink_metadata(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {
            let raw = std::fs::read(file).ok()?;
            if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
                return None;
            }
            String::from_utf8(raw).ok()?
        }
    };
    let rows = publish_rows(&text)?;
    // `prompt_version()` reads the prompt first; a missing one raises.
    let prompt = std::fs::read(cards_repo()?.join("prompts/card-explainer.md")).ok()?;
    if String::from_utf8(prompt).ok()?.contains('\r') {
        return None;
    }
    let rows = match rows {
        Ok(rows) => rows,
        Err(class) => {
            args.accept(&["dry_run", "keep"]); // There are no cards.
            make_dirs(&ctx.root, &["tutor"])?;
            super::rust04::error_row(ctx, "cards.publish", class);
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("{class}: the cards file is not a list of cards\n"),
                code: 1,
                emit_event: false,
            });
        }
    };
    plain_rows(&rows)?;
    let mut outcome = publish_write(args, ctx, &store, &rows, file)?;
    if careerbrew_tutor::public::application_log_unreadable(&ctx.root) {
        outcome.stderr.insert_str(
            0,
            "Warning: application log unreadable. Skipped the applied-company check.\n",
        );
    }
    Some(outcome)
}

// ---------- wave 7: work project add errors ----------

/// Python's `repr()` of printable ASCII text with no quote or backslash.
fn py_repr(text: &str) -> Option<String> {
    (printable(text) && !text.contains(['\'', '\\'])).then(|| format!("'{text}'"))
}

/// `projects.parse_days`: the days, or the `ProjectError` text. None when
/// the text is not printable ASCII or too long to read for sure.
fn parse_days(text: &str) -> Option<Result<u64, String>> {
    let error = || -> Option<Result<u64, String>> {
        Some(Err(format!(
            "stale-after must look like 7d or 2w, not {}",
            py_repr(text)?
        )))
    };
    if !printable(text) {
        return None;
    }
    let body = text.trim_matches(' ');
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let unit = body[digits..].trim_start_matches(' ');
    if digits == 0 || !matches!(unit, "" | "d" | "w") {
        return error();
    }
    if digits > 12 {
        return None;
    }
    let value: u64 = body[..digits].parse().ok()?;
    if value < 1 {
        return error();
    }
    Some(Ok(value * if unit == "w" { 7 } else { 1 }))
}

/// What `date.fromisoformat` does with an event day.
enum Day {
    /// A plain `YYYY-MM-DD` day: Python keeps it as typed.
    Valid,
    /// Text Python surely rejects (empty, or a character no ISO form has).
    Invalid,
    /// Any other form (a week date, a basic form): left to Python.
    Unsure,
}

fn iso_day(text: &str) -> Day {
    if text.is_empty()
        || text
            .chars()
            .any(|c| !(c.is_ascii_digit() || c == '-' || c == 'W'))
    {
        return Day::Invalid;
    }
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return Day::Unsure;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        text[..4].parse::<i32>(),
        text[5..7].parse::<u32>(),
        text[8..10].parse::<u32>(),
    ) else {
        return Day::Unsure;
    };
    if year >= 1 && civil_days(i64::from(year), month, day).is_some() {
        Day::Valid
    } else {
        Day::Unsure
    }
}

/// `projects.graph_problems`, as the `"; "`-joined `ProjectError` parts;
/// None when a record holds a parent or links Python reads differently.
fn graph_messages(every: &[(String, Canon)]) -> Option<Vec<String>> {
    let mut names: Vec<&str> = every.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    let record = |name: &str| every.iter().find(|(n, _)| n == name).map(|(_, r)| r);
    let mut out = Vec::new();
    for name in &names {
        let rec = record(name)?;
        let parent = parent_of(rec)?;
        if parent == *name {
            out.push(format!("{name}: a project cannot be its own parent"));
        } else if !parent.is_empty() && !names.contains(&parent.as_str()) {
            out.push(format!(
                "{name}: parent {parent} is not a project (fix: add {parent} first, or leave parent empty)"
            ));
        }
        for link in links_of(rec)? {
            if link == *name {
                out.push(format!("{name}: a project cannot link to itself"));
            } else if !names.contains(&link.as_str()) {
                out.push(format!(
                    "{name}: link {link} is not a project (fix: add {link} first, or drop the link)"
                ));
            }
        }
    }
    let mut loops: Vec<Vec<String>> = Vec::new();
    for name in &names {
        let mut chain = vec![(*name).to_owned()];
        let mut cur = parent_of(record(name)?)?;
        while names.contains(&cur.as_str()) && !chain.contains(&cur) {
            chain.push(cur.clone());
            cur = parent_of(record(&cur)?)?;
        }
        if chain.contains(&cur) && chain.last() != Some(&cur) {
            let at = chain.iter().position(|n| *n == cur)?;
            let ring = chain[at..].to_vec();
            let mut key = ring.clone();
            key.sort();
            if !loops.contains(&key) {
                let first = key[0].clone();
                loops.push(key);
                let mut shown = ring;
                shown.push(cur.clone());
                out.push(format!(
                    "{first}: parents loop: {} (fix: clear one of these parents)",
                    shown.join(" -> ")
                ));
            }
        }
    }
    Some(out)
}

/// The `ProjectError` `projects.add` raises for these records, or None
/// when it raises none (the add then saves a random id: Python runs it).
#[allow(clippy::too_many_arguments)]
fn add_record(
    every: &[(String, Canon)],
    name: &str,
    stale: &str,
    title: &str,
    group: &str,
    parent: &str,
    links: &[String],
    kind: &str,
    event_on: &str,
) -> Option<Result<Pairs, String>> {
    if !every.iter().all(|(n, _)| !n.is_empty() && printable(n)) {
        return None;
    }
    if every.iter().any(|(n, _)| n == name) {
        return Some(Err(format!(
            "project {name} already exists (see `careerbrew work project show {name}`)"
        )));
    }
    if let Err(message) = parse_days(stale)? {
        return Some(Err(message));
    }
    let mut fresh: Pairs = Vec::new();
    for (value, key, limit) in [(title, "title", 200), (group, "group", 60)] {
        if !value.is_empty() && value != "none" {
            match label(value, key, limit)? {
                Err(message) => return Some(Err(message)),
                Ok(text) if !text.is_empty() => {
                    fresh.push((Canon::Str(key.into()), Canon::Str(text)));
                }
                Ok(_) => {}
            }
        }
    }
    let parent = if parent == "none" {
        ""
    } else {
        parent.trim_matches(' ')
    };
    let mut kind_now = "";
    if !kind.is_empty() {
        if kind != "prep" && kind != "none" {
            return Some(Err(format!(
                "unknown project kind {kind}; use prep (or none to clear it)"
            )));
        }
        kind_now = if kind == "none" { "" } else { kind };
    }
    let event_on = if event_on.is_empty() || event_on == "none" {
        String::new()
    } else if let Some(day) = prep_event_day(event_on) {
        if kind_now != "prep" {
            return Some(Err(
                "only a prep project has an event day (fix: add --kind prep)".into(),
            ));
        }
        day
    } else {
        return event_day_refusal(event_on).map(Err);
    };
    let mut unique: Vec<Canon> = Vec::new();
    for link in links {
        let link = Canon::Str(link.clone());
        if !unique.contains(&link) {
            unique.push(link);
        }
    }
    if !parent.is_empty() {
        fresh.push((Canon::Str("parent".into()), Canon::Str(parent.into())));
    }
    if !unique.is_empty() {
        fresh.push((Canon::Str("links".into()), Canon::List(unique)));
    }
    let mut with_new = every.to_vec();
    with_new.push((name.to_owned(), Canon::Map(fresh.clone())));
    let problems = graph_messages(&with_new)?;
    if !problems.is_empty() {
        return Some(Err(problems.join("; ")));
    }
    put_opt(&mut fresh, "kind", kind_now);
    put_opt(&mut fresh, "event_on", &event_on);
    Some(Ok(fresh))
}

const OVERLAP_WARNING: &str = "warning: the name or parent overlaps an inactive project. Use --parent for related work, or resume the original with careerbrew work project activate <name>.\n";

/// `projects.overlaps_inactive`.
fn overlaps_inactive(every: &[(String, Canon)], name: &str, parent: &str) -> Option<bool> {
    let words: Vec<_> = name.split('-').filter(|word| !word.is_empty()).collect();
    let parent = if parent == "none" { "" } else { parent.trim() };
    let mut overlap = false;
    for (existing, record) in every {
        let record = plain_map(record)?;
        if shown_text(record, "kind")? == "promise" {
            continue;
        }
        if !get(record, "archived_at").is_some_and(truthy)
            && shown_text(record, "status")? != "inactive"
        {
            continue;
        }
        overlap |= existing.split('-').any(|word| words.contains(&word))
            || (!parent.is_empty()
                && (existing == parent || shown_text(record, "parent")? == parent));
    }
    Some(overlap)
}

fn project_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = typed_name(args)?;
    let text = |key: &str| args.text(key).unwrap_or("");
    let (stale, title, group, parent, kind, event_on) = (
        args.text("stale_after")?,
        text("title"),
        text("group"),
        text("parent"),
        text("kind"),
        text("event_on"),
    );
    let links = args.list("link");
    let every_text = [stale, parent, kind, event_on];
    if !every_text.iter().all(|t| printable(t))
        || ![title, group].iter().all(|t| typed_line(t))
        || !links.iter().all(|t| printable(t))
    {
        return None;
    }
    let vault = vault_context()?;
    let store = vault.store();
    let settings = read_map(&store, &ctx.root.join("settings.yaml"))?;
    // `new_record` reads `calendar.now()` before it parses the days.
    if !clock_safe(&settings) {
        return None;
    }
    if !valid_name(name) {
        // `cmd_work_project` warns about an overlap before `add` refuses.
        let every = load_projects(&store, &ctx.root)?;
        let overlap = overlaps_inactive(&every, name, parent)?;
        let mut said = writer_early_error(
            ctx,
            "a project name uses lowercase letters, digits, and dashes (max 40)",
        )?;
        if overlap {
            said.stdout.insert_str(0, OVERLAP_WARNING);
        }
        return Some(said);
    }
    let typed = text("memory");
    let expanded = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => std::env::var("HOME")
            .ok()
            .map(|home| format!("{}{rest}", home.trim_end_matches('/'))),
        Some(_) => None,
        None => Some(typed.to_owned()),
    };
    let index = expanded
        .as_deref()
        .and_then(|path| index_refusal(name, typed, path));
    // As `work project memory`: read the expanded path, keep a file as typed.
    let memory = expanded
        .and_then(|path| memory_target(&ctx.root, name, &path))
        .map(|mut memory| {
            if memory.log.is_none() {
                memory.value = typed.to_owned();
            }
            memory
        });
    super::rust16::pin_clock(&ctx.root)?;
    let created = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    // One `uuid4().hex`, drawn here so the plan made before and under the
    // lock is the same.
    let id = careerbrew_projects::projects::new_record()["incarnation_id"]
        .as_str()?
        .to_owned();
    let overlapped = std::cell::Cell::new(false);
    let mut done = project_write_after(
        ctx,
        |store| {
            let mut every = load_projects(store, &ctx.root)?;
            let overlap = overlaps_inactive(&every, name, parent)?;
            overlapped.set(overlap);
            let parent = if parent == "none" { "" } else { parent.trim() };
            let fields = match add_record(
                &every, name, stale, title, group, parent, links, kind, event_on,
            )? {
                Err(message) => return Some(Change::Error(message)),
                Ok(fields) => fields,
            };
            let days = parse_days(stale)?.ok()?;
            // Python looks at the path after every other check of the record.
            if let Some(message) = &index {
                return Some(Change::Error(message.clone()));
            }
            let memory = memory.as_ref()?;
            // `projects.add`: notes of its own are the project's first source.
            let sources: Vec<Canon> = (!memory.value.is_empty())
                .then(|| {
                    Canon::Map(vec![
                        (Canon::Str("kind".into()), Canon::Str("memory".into())),
                        (Canon::Str("ref".into()), Canon::Str(memory.value.clone())),
                        (Canon::Str("checked_at".into()), Canon::Null),
                        (Canon::Str("status".into()), Canon::Str(String::new())),
                    ])
                })
                .into_iter()
                .collect();
            let mut record: Pairs = vec![
                (Canon::Str("incarnation_id".into()), Canon::Str(id.clone())),
                (Canon::Str("created_at".into()), Canon::Str(created.clone())),
                (
                    Canon::Str("memory".into()),
                    Canon::Str(memory.value.clone()),
                ),
                (
                    Canon::Str("stale_after_days".into()),
                    Canon::Int(days.into()),
                ),
                (Canon::Str("sources".into()), Canon::List(sources)),
                (Canon::Str("tasks".into()), Canon::List(Vec::new())),
            ];
            record.extend(fields);
            let mut out = String::new();
            if overlap {
                out.push_str(OVERLAP_WARNING);
            }
            out.push_str(&format!("project {name} added (stale after {days}d)\n"));
            if kind == "prep" {
                open_tasks(store, &ctx.root)?;
                let readiness = careerbrew_projects::views::prep(name, &record)?;
                let readiness_json = careerbrew_setup::value::from_canon(&readiness);
                let total = readiness_json["total"].as_u64()?;
                out.push_str(&format!(
                    "{name} is a prep project: it is done only when these {total} gates pass\n"
                ));
                for line in prep_lines(name, &readiness)? {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            every.push((name.to_owned(), Canon::Map(record)));
            Some(Change::Save {
                yaml: save_yaml(&every)?,
                out,
                event: Some(vec![("action", quoted("add")), ("status", quoted("ok"))]),
            })
        },
        |store| start_log(store, name, memory.as_ref()?),
    )?;
    // A refusal for an overlapping name says why, as a saved project does.
    if done.code != 0 && overlapped.get() {
        done.stdout.insert_str(0, OVERLAP_WARNING);
    }
    Some(done)
}

/// Whether `add_project` can read the project records: ask before the first
/// write of a command that ends by adding one.
pub(super) fn can_add_project(ctx: &Ctx) -> bool {
    let Some(vault) = vault_context() else {
        return false;
    };
    (ctx.root.join("work").is_dir() || absent(&ctx.root.join("work")))
        && load_projects(&vault.store(), &ctx.root).is_some()
}

/// `projects.add(name)` that ignores `ProjectError`: a name it will not take
/// or a record already there changes nothing. None when the write failed.
pub(super) fn add_project(ctx: &Ctx, name: &str) -> Option<()> {
    if !valid_name(name) {
        return Some(());
    }
    let vault = vault_context()?;
    let every = load_projects(&vault.store(), &ctx.root)?;
    if every.iter().any(|(known, _)| known == name)
        || add_record(&every, name, "7", "", "", "", &[], "", "")?.is_err()
    {
        return Some(());
    }
    // `pin_clock` leaves a pin it does not take (minutes with an offset)
    // alone, and `now_local` reads that one itself.
    let _ = super::rust16::pin_clock(&ctx.root);
    let created = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let id = careerbrew_projects::projects::new_record()["incarnation_id"]
        .as_str()?
        .to_owned();
    project_write(ctx, |store| {
        let mut every = load_projects(store, &ctx.root)?;
        let fields = add_record(&every, name, "7", "", "", "", &[], "", "")?.ok()?;
        let text = |v: &str| Canon::Str(v.into());
        let mut record: Pairs = vec![
            (text("incarnation_id"), text(&id)),
            (text("created_at"), text(&created)),
            (text("memory"), text("")),
            (text("stale_after_days"), Canon::Int(7.into())),
            (text("sources"), Canon::List(Vec::new())),
            (text("tasks"), Canon::List(Vec::new())),
        ];
        record.extend(fields);
        every.push((name.to_owned(), Canon::Map(record)));
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out: String::new(),
            event: Some(vec![("action", quoted("add")), ("status", quoted("ok"))]),
        })
    })
    .filter(|outcome| outcome.code == 0)
    .map(|_| ())
}

// ---------- wave 7: work project show ----------

/// The pinned `_now()` in UTC seconds when Python reads it for sure: a
/// `CAREERBREW_NOW` with an offset, or one in a `UTC` zone setting.
fn pinned_utc(settings: &Pairs) -> Option<i64> {
    let pinned = careerbrew_vault::clock::read().ok()?;
    if !simple_now(&pinned) {
        return None;
    }
    if pinned.len() == 25 {
        return Some(local_secs(&pinned[..19])? - offset_secs(&pinned[19..])?);
    }
    match get(settings, "timezone") {
        Some(Canon::Str(zone)) if zone == "UTC" || zone == "Etc/UTC" => {}
        _ => return None,
    }
    local_secs(&pinned)
}

/// `_now()` in UTC seconds: `pinned_utc` when a clock is pinned, else the
/// real clock. A person never pins it (#3187).
fn now_utc_secs(settings: &Pairs) -> Option<i64> {
    match careerbrew_vault::clock::read() {
        Ok(pin) if !pin.is_empty() => pinned_utc(settings),
        Ok(_) | Err(std::env::VarError::NotPresent) => Some(chrono::Utc::now().timestamp()),
        Err(_) => None,
    }
}

/// Days since 1970-01-01 of a valid proleptic Gregorian day.
fn civil_days(year: i64, month: u32, day: u32) -> Option<i64> {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let size = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day < 1 || day > size {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// `YYYY-MM-DDTHH:MM:SS` as seconds since the epoch, read as UTC.
fn local_secs(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 19
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<u32> {
        let part = &text[from..to];
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let days = civil_days(i64::from(num(0, 4)?), num(5, 7)?, num(8, 10)?)?;
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(days * 86_400 + i64::from(hour * 3600 + minute * 60 + second))
}

/// `+HH:MM` or `-HH:MM` as seconds east of UTC.
fn offset_secs(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 6 || b[3] != b':' || !b[1..3].iter().chain(&b[4..]).all(u8::is_ascii_digit) {
        return None;
    }
    let (hours, minutes): (i64, i64) = (text[1..3].parse().ok()?, text[4..].parse().ok()?);
    if hours > 23 || minutes > 59 {
        return None;
    }
    match b[0] {
        b'+' => Some(hours * 3600 + minutes * 60),
        b'-' => Some(-(hours * 3600 + minutes * 60)),
        _ => None,
    }
}

/// A `checked_at` stamp as `check` writes it (`+00:00`, whole seconds).
fn stamp_secs(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 25 || !text.ends_with("+00:00") || b[10] != b'T' {
        return None;
    }
    local_secs(&text[..19])
}

/// A text field `p.get(key, "")` that prints when truthy: None for a
/// value Python would print another way.
fn shown_text(pairs: &Pairs, key: &str) -> Option<String> {
    match get(pairs, key) {
        None => Some(String::new()),
        Some(value) if !truthy(value) => Some(String::new()),
        Some(Canon::Str(text)) if printable(text) => Some(text.clone()),
        Some(_) => None,
    }
}

/// A source status, as Python takes it: anything but a line break.
fn status_line(text: &str) -> bool {
    !text.contains('\n')
}

/// A status can hold copied text: each control character is printed as text,
/// so an escape sequence cannot clear or change the terminal.
fn visible(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            c if c.is_control() => format!("\\x{:02x}", u32::from(c)),
            c => c.to_string(),
        })
        .collect()
}

/// Stored text only the owner's terminal prints: any language, one line.
fn one_line(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// `shown_text` for such a field.
fn owner_text(pairs: &Pairs, key: &str) -> Option<String> {
    match get(pairs, key) {
        None => Some(String::new()),
        Some(value) if !truthy(value) => Some(String::new()),
        Some(Canon::Str(text)) if one_line(text) => Some(text.clone()),
        Some(_) => None,
    }
}

/// One source row of `projects.show`.
struct Row {
    kind: String,
    reference: String,
    /// Tenths of a day since the last check; None when never checked.
    age: Option<i64>,
    reference_reason: String,
    stale: bool,
    stale_reason: String,
    /// The last check's note; read only for the owner's terminal.
    status: String,
}

fn show_rows(
    record: &Pairs,
    limit: i64,
    now: Option<i64>,
    show: bool,
    reading: &careerbrew_projects::views::Reading,
) -> Option<Vec<Row>> {
    let Some(Canon::List(sources)) = get(record, "sources") else {
        return None;
    };
    let mut rows = Vec::new();
    for source in sources {
        let s = plain_map(source)?;
        let (Some(Canon::Str(kind)), Some(Canon::Str(reference))) = (get(s, "kind"), get(s, "ref"))
        else {
            return None;
        };
        if !printable(kind) || !typed_line(reference) {
            return None;
        }
        let seconds = match get(s, "checked_at") {
            None => None,
            Some(value) if !truthy(value) => None,
            Some(Canon::Str(stamp)) => Some(now? - stamp_secs(stamp)?),
            Some(_) => return None,
        };
        let age = seconds.map(|seconds| {
            let days = seconds as f64 / 86_400.0;
            (careerbrew_projects::python_round(days, 1) * 10.0).round() as i64
        });
        let reference_reason = match get(s, "reference") {
            Some(Canon::Bool(true)) => "marked as a reference".into(),
            Some(Canon::Bool(false)) => String::new(),
            None | Some(Canon::Null) => reading.unreadable_reason(reference, kind)?,
            _ => return None,
        };
        let stale =
            reference_reason.is_empty() && seconds.is_none_or(|seconds| seconds > limit * 86_400);
        let stale_reason = shown_text(s, "stale_reason")?;
        let status = if show {
            match get(s, "status") {
                Some(Canon::Str(text)) if status_line(text) => text.clone(),
                _ => owner_text(s, "status")?,
            }
        } else {
            String::new()
        };
        rows.push(Row {
            kind: kind.clone(),
            reference: reference.clone(),
            age,
            reference_reason,
            stale,
            stale_reason,
            status,
        });
    }
    // Never checked first, then oldest; references last (a stable sort).
    rows.sort_by_key(|r| {
        (
            !r.reference_reason.is_empty(),
            r.age.is_some(),
            -r.age.unwrap_or(0),
        )
    });
    Some(rows)
}

/// The open task ids `priorities.load()` keeps, when every task has a
/// shape it reads the same way.
fn open_tasks(store: &Store, root: &Path) -> Option<Vec<(String, Option<Canon>)>> {
    let top = read_map(store, &root.join("work").join("tasks.yaml"))?;
    let tasks = match get(&top, "tasks") {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    let mut open = Vec::new();
    for task in tasks {
        let pairs = plain_map(task)?;
        if get(pairs, "link").is_some() {
            return None;
        }
        let is_open = match get(pairs, "status") {
            None => true,
            Some(Canon::Str(status)) => status == "open",
            Some(_) => false,
        };
        if is_open {
            let Some(Canon::Str(id)) = get(pairs, "id") else {
                return None;
            };
            open.push((id.clone(), get(pairs, "title").cloned()));
        }
    }
    Some(open)
}

/// `_age(round(days, 1))` for an age in tenths of a day.
fn age_text(age: Option<i64>) -> String {
    match age {
        None => "never checked".into(),
        Some(tenths) => format!(
            "{}d ago",
            careerbrew_projects::python_g(tenths as f64 / 10.0)
        ),
    }
}

/// `p.get("proposed", [])` as (kind, ref) pairs.
fn proposed_of(record: &Pairs) -> Option<Vec<(String, String)>> {
    match get(record, "proposed") {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| {
                let pairs = plain_map(item)?;
                match (get(pairs, "kind"), get(pairs, "ref")) {
                    (Some(Canon::Str(kind)), Some(Canon::Str(reference)))
                        if printable(kind) && printable(reference) =>
                    {
                        Some((kind.clone(), reference.clone()))
                    }
                    _ => None,
                }
            })
            .collect(),
        Some(_) => None,
    }
}

pub(super) fn project_reading(
    ctx: &Ctx,
    policy: &serde_json::Value,
) -> Option<careerbrew_projects::views::Reading> {
    let plugins = careerbrew_setup::redaction::installed()?;
    Some(careerbrew_projects::views::Reading {
        data_root: ctx.root.clone(),
        home: std::env::var_os("HOME")?.into(),
        now: careerbrew_teacher::now_local(&ctx.root),
        agent_reads: plugins
            .iter()
            .flat_map(|plugin| careerbrew_setup::value::strings(plugin.manifest.get("agent_reads")))
            .collect(),
        allowed_hosts: match policy.get("allowed_hosts")? {
            value if value.is_null() => None,
            value => Some(
                value
                    .as_array()?
                    .iter()
                    .map(|host| host.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?,
            ),
        },
    })
}

/// `work project show <name>` with native readers. The owner's terminal
/// also gets the title, each status note and each next step's title.
fn project_show(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let name = typed_name(args)?;
    let vault = vault_context()?;
    let store = vault.store();
    let settings = read_map(&store, &ctx.root.join("settings.yaml"))?;
    if !clock_safe(&settings) {
        return None;
    }
    if !(ctx.root.join("work").is_dir() || absent(&ctx.root.join("work"))) {
        return None;
    }
    let every = load_projects(&store, &ctx.root)?;
    if !every.iter().all(|(n, _)| !n.is_empty() && printable(n)) {
        return None;
    }
    if let Some(message) = unknown_text(&every, name)? {
        make_dirs(&ctx.root, &["work"])?;
        return project_error(ctx, &message);
    }
    let record = plain_map(&every.iter().find(|(n, _)| n == name)?.1)?;
    let prep = if matches!(get(record, "kind"), Some(Canon::Str(kind)) if kind == "prep") {
        Some(careerbrew_projects::views::prep(name, record)?)
    } else {
        None
    };
    let limit = match get(record, "stale_after_days") {
        None => 7,
        Some(Canon::Int(n)) => n.to_string().parse::<i64>().ok()?,
        Some(_) => return None,
    };
    if !(-1_000_000..=1_000_000).contains(&limit) {
        return None;
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let reading = project_reading(ctx, &policy)?;
    super::rust16::pin_clock(&ctx.root)?;
    let rows = show_rows(record, limit, Some(reading.now.timestamp()), show, &reading)?;
    let open = open_tasks(&store, &ctx.root)?;
    let tasks = match get(record, "tasks") {
        Some(Canon::List(tasks)) => tasks,
        None => return cli_error(ctx, "work.project", "keyerror", "'tasks'"),
        Some(_) => return None,
    };
    let mut linked: Vec<&str> = Vec::new();
    for task in tasks {
        match task {
            Canon::Str(task) if printable(task) => linked.push(task),
            _ => return None,
        }
    }
    let proposed = proposed_of(record)?;
    let group = owner_text(record, "group")?;
    if !typed_line(&group) {
        return None;
    }
    let parent = shown_text(record, "parent")?;
    let links = links_of(&Canon::Map(record.clone()))?;
    if !links.iter().all(|link| printable(link)) {
        return None;
    }
    let mut children = Vec::new();
    let mut linked_from = Vec::new();
    for (other, rec) in &every {
        let pairs = plain_map(rec)?;
        if get(pairs, "parent") == Some(&Canon::Str(name.to_owned())) {
            children.push(other.as_str());
        }
        if links_of(rec)?.iter().any(|link| link == name) {
            linked_from.push(other.as_str());
        }
    }
    children.sort_unstable();
    linked_from.sort_unstable();
    let mut out = format!("{name}: stale after {limit}d\n");
    if show {
        let title = owner_text(record, "title")?;
        if !title.is_empty() {
            out.push_str(&format!("  title: {title}\n"));
        }
    }
    if let Some(Canon::Str(day)) = get(record, "quiet_until") {
        if !day.is_empty() && printable(day) {
            out.push_str(&format!("  quiet until {day}\n"));
        }
    }
    for (key, value) in [("group", &group), ("parent", &parent)] {
        if !value.is_empty() {
            out.push_str(&format!("  {key}: {value}\n"));
        }
    }
    let links: Vec<&str> = links.iter().map(String::as_str).collect();
    for (label, items) in [
        ("children", &children),
        ("links", &links),
        ("linked from", &linked_from),
    ] {
        if !items.is_empty() {
            out.push_str(&format!("  {label}: {}\n", items.join(", ")));
        }
    }
    if let Some(prep) = prep {
        for line in prep_lines(name, &prep)? {
            out.push_str(&line);
            out.push('\n');
        }
    }
    for row in &rows {
        let who = reading.reader(&row.kind, &row.reference)?;
        let mark = if !row.reference_reason.is_empty() {
            "ref  "
        } else if row.stale {
            "STALE"
        } else {
            "ok   "
        };
        out.push_str(&format!(
            "  {mark}  {:<8} {}  {}  read by {who}",
            row.kind,
            row.reference,
            age_text(row.age)
        ));
        if !row.status.is_empty() {
            out.push_str(&format!("  {}", visible(&row.status)));
        }
        out.push('\n');
        if !row.reference_reason.is_empty() {
            out.push_str(&format!(
                "         reference, never stale: {} (track it: careerbrew work project reference {name} {} --off)\n",
                row.reference_reason, row.reference
            ));
        } else if row.stale && who == "agent" {
            out.push_str(&format!(
                "         why stale: the agent reads it (plugin agent_reads) (fix: read it with the agent's own tools, then careerbrew work project check {name} {} --status \"<one line>\")\n",
                row.reference
            ));
        } else if !row.stale_reason.is_empty() {
            out.push_str(&format!("         why stale: {}\n", row.stale_reason));
        }
    }
    for (kind, reference) in &proposed {
        out.push_str(&format!(
            "  proposed: {kind} {reference} (add: careerbrew work project source {name} {kind} {reference})\n"
        ));
    }
    for task in linked {
        // Python keys the open tasks by id: the last one wins.
        if let Some((_, title)) = open.iter().rfind(|(id, _)| id == task) {
            out.push_str(&format!("  next: {task}"));
            if show {
                match title {
                    Some(Canon::Str(title)) if title.split('\n').all(one_line) => {
                        out.push_str(&format!(" {title}"));
                    }
                    _ => return None,
                }
            }
            out.push('\n');
        }
    }
    said(out, 0)
}

// ---------- wave 7: work project sync ----------

const SYNC_OFF: &str =
    "project memory sync is off (turn it on: careerbrew config set project_memory_sync true)";

const SYNC_IDLE: &str = concat!(
    "memory in: 0 changed file(s): 0 new source(s), 0 proposed, 0 link(s), 0 status line(s)\n",
    "memory out: 0 new note(s) in 0 project(s)\n",
);

const SYNC_NOTES_OFF: &str = "note: business reading is off here: no notes written (run it in your terminal, or a plugin sets agent_may_read_business)\n";

/// True when the note writer reads this stored work item as Python does: the
/// fields it prints are text, and its time is one the writer reads or one
/// that is no date at all. Python also reads compact and week dates.
fn proven_item(row: &Canon) -> bool {
    let Some(fields) = plain_map(row) else {
        return false;
    };
    let texts = [
        "title", "at", "url", "source", "kind", "channel", "repo", "triage",
    ];
    if !texts
        .iter()
        .all(|key| matches!(get(fields, key), None | Some(Canon::Null | Canon::Str(_))))
    {
        blame::<()>("printed field that is not text");
        return false;
    }
    matches!(get(fields, "id"), Some(Canon::Str(_)))
        && matches!(get(fields, "personal"), None | Some(Canon::Bool(_)))
        && match get(fields, "team") {
            None | Some(Canon::Null) => true,
            Some(Canon::List(names)) => names.iter().all(|name| matches!(name, Canon::Str(_))),
            Some(_) => false,
        }
        && match get(fields, "at") {
            Some(Canon::Str(at)) => {
                let at = at.trim();
                let year = at.len() >= 4 && at.bytes().take(4).all(|byte| byte.is_ascii_digit());
                // Python cuts the day out of this text, so only a date
                // written `YYYY-MM-DD` is proven here.
                let dashed = at.get(4..5) == Some("-") && at.get(7..8) == Some("-");
                if year && !dashed {
                    blame::<()>("compact or week-form time");
                }
                !year || (dashed && careerbrew_vault::clock::parse(at).is_ok())
            }
            _ => true,
        }
}

/// What [`sync_ready`] found.
pub(super) struct SyncReady {
    enabled: bool,
    has_work: bool,
    /// Saved source refs have an old form, so the caller repairs them first.
    pub(super) repair: bool,
}

/// Every stored input the memory engine reads, proven before it runs. None
/// for one only Python reads.
pub(super) fn sync_ready(ctx: &Ctx, show: bool) -> Option<SyncReady> {
    let vault = vault_context()?;
    let store = vault.store();
    let settings = read_map(&store, &ctx.root.join("settings.yaml"))?;
    let enabled = match get(&settings, "project_memory_sync") {
        None => true,
        Some(Canon::Bool(flag)) => *flag,
        Some(_) => return None,
    };
    let work = ctx.root.join("work");
    for path in [work.clone(), work.join("feed")] {
        if !(path.is_dir() || absent(&path)) {
            return None;
        }
    }
    let feed = store
        .read_jsonl(&work.join("feed/events.jsonl"), false)
        .ok()?;
    if !feed.iter().all(proven_item) {
        return None; // `proven_item` names the reason.
    }
    if show
        && !matches!(
            get(&settings, "project_priority"),
            None | Some(Canon::List(_))
        )
    {
        return None;
    }
    if show {
        let evidence = store.read_jsonl(&work.join("evidence.jsonl"), false).ok()?;
        if !evidence.iter().all(proven_item) {
            return None;
        }
    }
    let every = load_projects(&store, &ctx.root)?;
    let mut has_memory = false;
    let mut has_sources = false;
    for (_, record) in &every {
        let pairs = plain_map(record)?;
        let Some(Canon::List(sources)) = get(pairs, "sources") else {
            return None;
        };
        has_sources |= !sources.is_empty();
        if let Some(memory) = get(pairs, "memory").filter(|value| truthy(value)) {
            let Canon::Str(memory) = memory else {
                return None;
            };
            let expanded = crate::events::expand_user(memory, std::env::var("HOME").ok())?;
            let file = ctx.root.join(expanded);
            // Not written yet: the synchronizer starts it when a note fits.
            if absent(&file) {
                has_memory = true;
                continue;
            }
            if !file.is_file() {
                return None;
            }
            if file
                .canonicalize()
                .ok()?
                .starts_with(ctx.root.canonicalize().ok()?)
            {
                if !seal_is_certain(&ctx.root, &file) {
                    return None;
                }
                store.read_text_nofollow(&file, false).ok()?;
            } else {
                // Python reads it with `errors="replace"`, as the engine does.
                std::fs::read(&file).ok()?;
            }
            has_memory = true;
        }
    }
    let has_personal = feed.iter().any(|row| {
        plain_map(row).and_then(|fields| get(fields, "personal")) == Some(&Canon::Bool(true))
    });
    if enabled || has_personal {
        // Both importing and removing notes read the sync state.
        let state = store
            .read_json(&work.join("memory-sync.json"), Canon::Null, false)
            .ok()?;
        if truthy(&state) {
            let state = plain_map(&state)?;
            if let Some(files) = get(state, "files") {
                for (_, file) in plain_map(files)? {
                    plain_map(file)?;
                }
            }
        }
    }
    let has_work = has_sources || has_memory || has_personal;
    let mut repair = false;
    if has_work {
        // Old refs are repaired with Python's ref reader before the memory
        // engine reads them. A ref that reader cannot judge hands over here.
        repair = super::rust28absorb::normalized_already(&every).is_none();
        if repair {
            // The repaired file must also be one this writer can save.
            let mut repaired = every.clone();
            super::rust28absorb::normalize_for_add(&mut repaired, false)?;
            save_yaml(&repaired)?;
        }
        for name in [
            ".projects.yaml.lock",
            ".memory-sync.lock",
            "memory-sync.json",
        ] {
            if !super::record_state::usable(&ctx.root, &work.join(name)) {
                return None;
            }
        }
    }
    Some(SyncReady {
        enabled,
        has_work,
        repair,
    })
}

/// Preflight the stored inputs and locks before handing sync to the memory engine.
fn project_sync(ctx: &Ctx) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let SyncReady {
        enabled,
        has_work,
        repair,
    } = sync_ready(ctx, show)?;
    let work = ctx.root.join("work");
    if has_work {
        let vault = vault_context()?;
        super::rust16::pin_clock(&ctx.root)?;
        if repair && save_repaired_sources(ctx, &vault.store()).is_none() {
            return cli_error(
                ctx,
                "work.project",
                "runtimeerror",
                "could not complete project memory sync",
            );
        }
        let result = careerbrew_memory::memory_sync::run_with_reporting(&ctx.root, show, true);
        return match result {
            Ok(result) => sync_result(ctx, &result),
            Err(error) => cli_error(
                ctx,
                "work.project",
                &error.class.to_ascii_lowercase(),
                &error.message,
            )
            .or_else(|| {
                cli_error(
                    ctx,
                    "work.project",
                    "runtimeerror",
                    "could not complete project memory sync",
                )
            }),
        };
    }
    under_lock(ctx, || ())?;
    if enabled {
        let lock = work.join(".memory-sync.lock");
        careerbrew_vault::lock::with_exact_lock(&lock, || ()).ok()?;
    }
    make_dirs(&ctx.root, &["work", "feed"])?;
    if enabled {
        let note = if show { "" } else { SYNC_NOTES_OFF };
        said(format!("{SYNC_IDLE}{note}"), 0)
    } else {
        said(format!("{SYNC_OFF}\n"), 0)
    }
}

/// The `work.memory.in` event of one import, when it read a file.
pub(super) fn emit_memory_in(ctx: &Ctx, input: &serde_json::Value) {
    let count = |key: &str| input[key].as_u64().unwrap_or(0);
    let (files, unreadable) = (count("files"), count("errors"));
    if files == 0 && unreadable == 0 {
        return;
    }
    emit_json(
        ctx,
        "work.memory.in",
        &[
            (
                "status",
                quoted(if unreadable == 0 { "ok" } else { "error" }),
            ),
            ("files", files.to_string()),
            ("sources", count("sources").to_string()),
            ("proposed", count("proposed").to_string()),
            ("links", count("links").to_string()),
            ("count", count("status").to_string()),
            ("errors", unreadable.to_string()),
        ],
    );
}

/// Saves the projects with their old source refs repaired, under the lock.
fn save_repaired_sources(ctx: &Ctx, store: &Store) -> Option<()> {
    under_lock(ctx, || {
        let mut every = load_projects(store, &ctx.root)?;
        super::rust28absorb::normalize_for_add(&mut every, false)?;
        let yaml = save_yaml(&every)?;
        store.prepare_write_key().ok()?;
        store
            .write_text(&ctx.root.join("work").join("projects.yaml"), &yaml)
            .ok()
    })?
}

fn sync_result(ctx: &Ctx, result: &serde_json::Value) -> Option<Outcome> {
    let input = &result["in"];
    let output = &result["out"];
    let counts = |row: &serde_json::Value, key: &str| row[key].as_u64().unwrap_or(0);
    let (files, sources, proposed, links, status, unreadable) = (
        counts(input, "files"),
        counts(input, "sources"),
        counts(input, "proposed"),
        counts(input, "links"),
        counts(input, "status"),
        counts(input, "errors"),
    );
    let (notes, projects, removed, errors) = (
        counts(output, "notes"),
        counts(output, "projects"),
        counts(output, "removed"),
        counts(output, "errors"),
    );
    emit_memory_in(ctx, input);
    if removed != 0 {
        emit_json(
            ctx,
            "work.memory.forget",
            &[("status", quoted("ok")), ("dropped", removed.to_string())],
        );
    }
    let review = output["review"].as_str().unwrap_or_default();
    if result["enabled"] != true {
        return said(format!("{review}{SYNC_OFF}\n"), 0);
    }
    if notes != 0 || errors != 0 {
        emit_json(
            ctx,
            "work.memory.out",
            &[
                ("status", quoted(if errors == 0 { "ok" } else { "error" })),
                ("notes", notes.to_string()),
                ("projects", projects.to_string()),
                ("errors", errors.to_string()),
            ],
        );
    }
    let mut shown = format!("{review}memory in: {files} changed file(s): {sources} new source(s), {proposed} proposed, {links} link(s), {status} status line(s)");
    if unreadable != 0 {
        shown.push_str(&format!(", {unreadable} unreadable"));
    }
    shown.push_str(&format!(
        "\nmemory out: {notes} new note(s) in {projects} project(s)"
    ));
    if removed != 0 {
        shown.push_str(&format!(", {removed} note(s) of personal events removed"));
    }
    shown.push('\n');
    if let Some(reason) = output["reason"]
        .as_str()
        .filter(|reason| !reason.is_empty())
    {
        shown.push_str(&format!("note: {reason}\n"));
    }
    said(shown, 0)
}

// ---------- wave 7: drill progress ----------

/// The data root as `paths.data_root()` prints it, or None when `pathlib`
/// could print it another way.
fn printed_root(ctx: &Ctx) -> Option<String> {
    let root_text = ctx.root.to_str()?;
    let given = std::env::var("CAREERBREW_HOME").ok()?;
    // Python prints the root as `pathlib` spells it.
    (given == root_text && typed_line(root_text)).then(|| super::pathlib_str(root_text))
}

/// The topics of `tutor.items()` in first-seen order, from the base bank
/// alone (no plugin knowledge, no generated gap items).
fn base_topics() -> Option<Vec<(String, String)>> {
    let repo = cards_repo()?;
    if !absent(&repo.join("knowledge").join("knowledge")) {
        return None;
    }
    let data = repo_yaml(&repo.join("knowledge").join("topics.yaml"))?;
    let items = match &data {
        value if !truthy(value) => return Some(Vec::new()),
        Canon::Map(_) => match get(plain_map(&data)?, "items") {
            None => return Some(Vec::new()),
            Some(Canon::List(items)) => items,
            Some(_) => return None,
        },
        _ => return None,
    };
    // `out[it["id"]] = ...`: a later item of an id keeps the first one's place.
    let mut by_id: Vec<(String, String)> = Vec::new();
    for item in items {
        let pairs = plain_map(item)?;
        let (Some(Canon::Str(id)), Some(Canon::Str(topic))) =
            (get(pairs, "id"), get(pairs, "topic"))
        else {
            return None;
        };
        if !printable(topic) {
            return None;
        }
        match by_id.iter_mut().find(|(known, _)| known == id) {
            Some(slot) => slot.1 = topic.clone(),
            None => by_id.push((id.clone(), topic.clone())),
        }
    }
    Some(by_id)
}

#[derive(Default)]
struct DrillHistory {
    scores: Vec<(String, f64)>,
    readiness: Vec<(String, f64)>,
    missed: Vec<(String, f64)>,
    mastery: std::collections::BTreeMap<String, serde_json::Value>,
    due: usize,
}

fn chart_point(row: &serde_json::Value, field: &str) -> Option<(String, f64)> {
    let value = row[field].as_f64()?;
    if !(0.0..=1.0).contains(&value) {
        return None;
    }
    let tick = row["at"].as_str()?.get(..16)?.replace('T', " ");
    Some((tick, value))
}

fn drill_history(store: &Store, tutor: &Path, items: &[(String, String)]) -> Option<DrillHistory> {
    use careerbrew_setup::value::from_canon;
    use careerbrew_tutor::{engine, fsrs::CardState};
    let paths = ["cards.json", "attempts.jsonl", "readiness.jsonl"].map(|file| tutor.join(file));
    for path in &paths {
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    let [states, answers, history] = paths;
    let at = std::panic::catch_unwind(careerbrew_tutor::now).ok()?;
    let mut report = DrillHistory::default();
    let mut cards = std::collections::BTreeMap::new();
    // `store.read_json(path, {}) or {}`.
    let raw = store.read_json(&states, Canon::Null, false).ok()?;
    let saved = match &raw {
        value if !truthy(value) => &[],
        value => plain_map(value)?.as_slice(),
    };
    for (id, row) in saved {
        let Canon::Str(id) = id else { return None };
        let state = CardState::from_json(&from_canon(row)).ok()?;
        report.due += usize::from(state.due <= at);
        cards.insert(id.clone(), state);
    }
    let mut attempts = Vec::new();
    for row in store.read_jsonl(&answers, false).ok()? {
        let row = from_canon(&row);
        row["item"].as_str()?;
        report.scores.push(chart_point(&row, "score")?);
        for key in row["missed"].as_array()? {
            let label = key.as_str()?;
            if let Some((_, n)) = report.missed.iter_mut().find(|(k, _)| k == label) {
                *n += 1.0;
            } else {
                report.missed.push((label.to_owned(), 1.0));
            }
        }
        attempts.push(row);
    }
    for row in store.read_jsonl(&history, false).ok()? {
        report
            .readiness
            .push(chart_point(&from_canon(&row), "readiness")?);
    }
    // Stable sorts preserve Python's first-seen order for tied bars.
    report.missed.sort_by(|a, b| b.1.total_cmp(&a.1));
    report.missed.truncate(8);
    let bank = items
        .iter()
        .map(|(id, topic)| (id.clone(), serde_json::json!({"topic":topic})))
        .collect();
    report.mastery = engine::mastery_for(&bank, &cards, attempts, at);
    Some(report)
}

/// `tutor.items()` after the base bank: plugin knowledge in plugin order,
/// then the generated gap items. A later item of an id keeps its place.
fn drill_topics(
    store: &Store,
    root: &Path,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<Vec<(String, String)>> {
    let mut by_id = base_topics()?;
    let mut files: Vec<PathBuf> =
        careerbrew_setup::redaction::plugin_resources(plugins, "knowledge")?
            .into_iter()
            .map(|(_, path)| path)
            .filter(|path| {
                matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("yaml" | "yml")
                )
            })
            .collect();
    files.push(root.join("tutor").join("gap-items.yaml"));
    for file in files {
        let data = store.read_yaml(&file, Canon::Null, false).ok()?;
        if !truthy(&data) {
            continue;
        }
        let items = match get(plain_map(&data)?, "items") {
            None => continue,
            Some(Canon::List(items)) => items,
            Some(_) => return None,
        };
        for item in items {
            let pairs = plain_map(item)?;
            let (Some(Canon::Str(id)), Some(Canon::Str(topic))) =
                (get(pairs, "id"), get(pairs, "topic"))
            else {
                return None;
            };
            if topic.chars().any(char::is_control) {
                return None;
            }
            match by_id.iter_mut().find(|(known, _)| known == id) {
                Some(slot) => slot.1 = topic.clone(),
                None => by_id.push((id.clone(), topic.clone())),
            }
        }
    }
    Some(by_id)
}

fn drill_progress(ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_reports::charts::{Fmt, Report};
    let root = printed_root(ctx)?;
    let plugins = careerbrew_setup::redaction::installed()?;
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    // A corporate machine blocks the drill group with Python's error.
    let machine = read_map(&store, &ctx.root.join("machine.yaml"))?;
    if let Some(Canon::Str(role)) = get(&machine, "role") {
        if let Some(message) = careerbrew_setup::machine::guard_decision("drill", role) {
            return ctx.python_error("drill.progress", "roleerror", &message);
        }
    }
    personal_role(&store, &ctx.root)?;
    let settings = read_map(&store, &ctx.root.join("settings.yaml"))?;
    if !clock_safe(&settings) {
        return None;
    }
    let tutor = ctx.root.join("tutor");
    let out_dir = ctx.root.join("out");
    for dir in [&tutor, &out_dir] {
        if !(dir.symlink_metadata().is_ok_and(|m| m.is_dir()) || absent(dir)) {
            return None;
        }
    }
    let page = out_dir.join("progress.html");
    if !(absent(&page) || std::fs::symlink_metadata(&page).is_ok_and(|m| m.is_file())) {
        return None;
    }
    let items = drill_topics(&store, &ctx.root, &plugins)?;
    let history = drill_history(&store, &tutor, &items)?;
    let target = if history.mastery.is_empty() {
        0.0
    } else {
        // `config.get("target_level")`: the saved value, else the team
        // and plugin defaults.
        let layers;
        let saved = match get(&settings, "target_level") {
            Some(value) => Some(value),
            None => {
                layers = ctx.team_layers()?;
                layers.get("target_level").map(|(value, _)| value)
            }
        };
        let level = match saved {
            None => "",
            Some(Canon::Str(level)) => level.as_str(),
            _ => return None,
        };
        let topics = careerbrew_tutor::engine::target_topics(level);
        careerbrew_tutor::engine::readiness_for(&history.mastery, &topics)
    };
    let percent = Fmt::Percent0.format(target);
    let attempts = history.scores.len();
    let mut rows = Vec::new();
    for (_, topic) in items {
        if !rows.iter().any(|(t, _)| *t == topic) {
            let score = history
                .mastery
                .get(&topic)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            rows.push((topic, score));
        }
    }
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut rep = Report::new(
        "Interview readiness",
        "Spaced repetition (FSRS) with binary rubrics. Private; stays on this machine.",
    );
    rep.kpis(&[
        ("readiness (target)".into(), percent.clone()),
        ("attempts".into(), attempts.to_string()),
        ("due now".into(), history.due.to_string()),
    ]);
    rep.bars("Mastery by topic", &rows, 1.0, Fmt::Percent0);
    rep.line(
        "Rubric score per attempt",
        &history.scores,
        1.0,
        Fmt::Percent0,
    );
    rep.line(
        "Readiness over time",
        &history.readiness,
        1.0,
        Fmt::Percent0,
    );
    let max = history.missed.first().map_or(1.0, |row| row.1);
    rep.bars(
        "Most-missed rubric criteria (count)",
        &history.missed,
        max,
        Fmt::Fixed0,
    );
    make_dirs(&ctx.root, &["tutor"])?;
    make_dirs(&ctx.root, &["out"])?;
    if careerbrew_vault::atomic::write_bytes(&page, rep.html().as_bytes()).is_err() {
        return said("error: could not save drill progress\n".into(), 1);
    }
    said(
        format!(
            "readiness {percent} over {attempts} attempt(s); chart: {root}/out/progress.html\n"
        ),
        0,
    )
}

// ---------- wave 8: signals ----------
//
// Serve `signals` when stdout is piped and policy hides the source and
// effect of each row. Only kinds, counts, weights and mutes print.
// `signals reset` supports inbox keys and PM labels in either home
// with the pinned clock. Every stamp must be in the subset of
// `datetime.fromisoformat` that `iso_micros` reads; any other shape refuses.

const SIGNAL_WINDOW_DAYS: i128 = 90;
const SIGNAL_MUTE_AFTER: i64 = 3;
const SIGNAL_MUTE_DAYS: i128 = 14;
const SIGNAL_DECIDED: &[&str] = &["accepted", "dismissed", "answered"];
const SIGNAL_PM_KINDS: &[&str] = &["cut", "rename", "part"];
const DAY_US: i128 = 86_400 * 1_000_000;

/// True when every map inside has distinct keys (`json.loads` keeps the
/// last of a repeated key; such a file goes to Python).
fn distinct_keys(value: &Canon) -> bool {
    match value {
        Canon::Map(pairs) => {
            pairs
                .iter()
                .enumerate()
                .all(|(i, (key, _))| pairs[..i].iter().all(|(other, _)| other != key))
                && pairs.iter().all(|(_, v)| distinct_keys(v))
        }
        Canon::List(items) => items.iter().all(distinct_keys),
        _ => true,
    }
}

/// `str(value or default)`: None refuses a truthy value that is no text.
fn text_or(value: Option<&Canon>, default: &str) -> Option<String> {
    match value {
        None => Some(default.to_owned()),
        Some(Canon::Str(text)) if !text.is_empty() => Some(text.clone()),
        Some(other) if !truthy(other) => Some(default.to_owned()),
        Some(_) => None,
    }
}

/// `datetime.fromisoformat(text)` as UTC microseconds (a naive time is UTC).
fn iso_micros(text: &str) -> Option<i128> {
    let (naive, offset) = careerbrew_vault::clock::parse(text).ok()?;
    let ahead = offset.map_or(0, |zone| zone.local_minus_utc());
    Some(i128::from(naive.and_utc().timestamp_micros()) - i128::from(ahead) * 1_000_000)
}

/// `_when(i.get("decided_at") or i.get("created_at"))`: the earliest time
/// for a missing value, None for a stamp `iso_micros` cannot read for sure.
fn decided_at(item: &Pairs) -> Option<i128> {
    let value = match get(item, "decided_at") {
        Some(v) if truthy(v) => Some(v),
        _ => get(item, "created_at"),
    };
    match value {
        Some(Canon::Str(text)) if !text.is_empty() => iso_micros(text),
        Some(other) if truthy(other) => None,
        _ => Some(i128::MIN),
    }
}

/// `signals.key(item)`: (kind, source).
fn signal_key(item: &Pairs) -> Option<(String, String)> {
    let kind = text_or(get(item, "kind"), "")?;
    let origin = text_or(get(item, "origin"), "")?;
    if origin.starts_with("plugin:") {
        return Some((kind, origin));
    }
    let data = match get(item, "data") {
        None => Vec::new(),
        Some(value) if !truthy(value) => Vec::new(),
        Some(value) => plain_map(value)?.clone(),
    };
    let project = text_or(get(&data, "project"), "")?;
    if !project.is_empty() {
        return Some((kind, format!("project:{project}")));
    }
    if kind == "project" {
        let what = text_or(get(&data, "kind"), "")?;
        if !what.is_empty() {
            return Some((kind, what));
        }
    }
    let src = text_or(get(&data, "source"), "careerbrew")?;
    let src = if src == "pr" {
        "github".to_owned()
    } else {
        src
    };
    Some((kind, src))
}

/// One key's counts (`signals.inbox_counts`).
struct SignalCounts {
    accepted: i64,
    dismissed: i64,
    run: i64,
    last: i128,
    question: bool,
}

type SignalKey = (String, String);

/// `store.read_json(path, {}) or {}` as a map; None for another shape.
pub(super) fn json_map(store: &Store, path: &Path) -> Option<Pairs> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let value = store.read_json(path, Canon::Map(Vec::new()), false).ok()?;
    if !distinct_keys(&value) {
        return None;
    }
    match value {
        Canon::Map(pairs) => Some(pairs),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

/// `telemetry._state()`: Python takes a `telemetry.json` that holds something
/// other than a map as empty.
pub(super) fn telemetry_state(store: &Store, path: &Path) -> Option<Pairs> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    match store.read_json(path, Canon::Map(Vec::new()), false).ok()? {
        value @ Canon::Map(_) if !distinct_keys(&value) => None,
        Canon::Map(pairs) => Some(pairs),
        _ => Some(Vec::new()),
    }
}

/// `signals._resets()`: key -> stamp, every value a text.
fn signal_resets(store: &Store, root: &Path) -> Option<Vec<(String, String)>> {
    let top = json_map(store, &root.join("day/signal-resets.json"))?;
    let resets = match get(&top, "resets") {
        None => return Some(Vec::new()),
        Some(Canon::Map(pairs)) => pairs,
        Some(_) => return None,
    };
    resets
        .iter()
        .map(|(key, value)| match (key, value) {
            (Canon::Str(key), Canon::Str(value)) => Some((key.clone(), value.clone())),
            _ => None,
        })
        .collect()
}

fn status_is(item: &Pairs, wanted: &[&str]) -> bool {
    matches!(get(item, "status"), Some(Canon::Str(s)) if wanted.contains(&s.as_str()))
}

/// `signals.inbox_counts()`, sorted by key. `now` is needed only when an
/// item is decided; None refuses.
fn inbox_counts(
    store: &Store,
    root: &Path,
    now: Option<i128>,
) -> Option<Vec<(SignalKey, SignalCounts)>> {
    let top = json_map(store, &root.join("day/inbox.json"))?;
    let items = match get(&top, "items") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let resets = signal_resets(store, root)?;
    let mut rows: Vec<(i128, SignalKey, &Pairs)> = Vec::new();
    for item in &items {
        let Canon::Map(item) = item else {
            return None;
        };
        if !status_is(item, SIGNAL_DECIDED) {
            continue;
        }
        let now = now?;
        let at = decided_at(item)?;
        if at < now - SIGNAL_WINDOW_DAYS * DAY_US {
            continue;
        }
        let key = signal_key(item)?;
        let joined = format!("{}|{}", key.0, key.1);
        if let Some((_, since)) = resets.iter().find(|(k, _)| *k == joined) {
            if !since.is_empty() && at <= iso_micros(since)? {
                continue;
            }
        }
        rows.push((at, key, item));
    }
    rows.sort_by_key(|row| row.0);
    let mut out: Vec<(SignalKey, SignalCounts)> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    for (at, key, item) in rows {
        match get(item, "decided_group") {
            Some(Canon::Str(group)) if !group.is_empty() => {
                if groups.contains(group) {
                    continue;
                }
                groups.push(group.clone());
            }
            Some(other) if truthy(other) => return None,
            _ => {}
        }
        let index = match out.iter().position(|(k, _)| *k == key) {
            Some(index) => index,
            None => {
                let question = matches!(get(item, "type"), Some(Canon::Str(t)) if t == "question");
                out.push((
                    key,
                    SignalCounts {
                        accepted: 0,
                        dismissed: 0,
                        run: 0,
                        last: 0,
                        question,
                    },
                ));
                out.len() - 1
            }
        };
        let counts = &mut out[index].1;
        if status_is(item, &["dismissed"]) {
            counts.dismissed += 1;
            counts.run += 1;
        } else {
            counts.accepted += 1;
            counts.run = 0;
        }
        counts.last = at;
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Some(out)
}

/// `round(x, 3)` in Python's `repr`: correctly rounded half to even on the
/// exact binary value, then the shortest text.
fn py_round3(x: f64) -> Option<String> {
    if !x.is_finite() || x < 0.0 {
        return None;
    }
    let exact = format!("{x:.80}");
    let (whole, frac) = exact.split_once('.')?;
    let head = frac.get(..3)?;
    let tail = frac.get(3..)?;
    let mut digits: Vec<u8> = whole.bytes().chain(head.bytes()).collect();
    let first = *tail.as_bytes().first()?;
    let rest_zero = tail[1..].bytes().all(|c| c == b'0');
    let odd = (digits[digits.len() - 1] - b'0') % 2 == 1;
    let up = first > b'5' || (first == b'5' && (!rest_zero || odd));
    if up {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                break;
            }
            at -= 1;
            if digits[at] == b'9' {
                digits[at] = b'0';
            } else {
                digits[at] += 1;
                break;
            }
        }
    }
    let text = String::from_utf8(digits).ok()?;
    let (int_part, frac_part) = text.split_at(text.len() - 3);
    let frac_part = frac_part.trim_end_matches('0');
    Some(format!(
        "{int_part}.{}",
        if frac_part.is_empty() { "0" } else { frac_part }
    ))
}

/// `signals.weight_of(counts)` as (value, Python text).
fn signal_weight(counts: &SignalCounts) -> Option<(f64, String)> {
    let (a, d) = (counts.accepted, counts.dismissed);
    if a + d > (1 << 50) {
        return None;
    }
    let raw = (2 * (a + 1)) as f64 / (a + d + 2) as f64;
    let clamped = raw.clamp(0.1, 1.0);
    let text = py_round3(clamped)?;
    Some((text.parse().ok()?, text))
}

fn signal_muted(counts: &SignalCounts, now: Option<i128>) -> Option<bool> {
    if !counts.question || counts.run < SIGNAL_MUTE_AFTER {
        return Some(false);
    }
    Some(now? - counts.last < SIGNAL_MUTE_DAYS * DAY_US)
}

/// A character Python's `splitlines` or `strip` reads another way than
/// this port does.
fn odd_char(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t') || matches!(c, '\u{2028}' | '\u{2029}' | '\u{85}')
}

/// A PM edit row's text field: absent, null or a text.
fn pm_text_ok(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Null) => true,
        Some(Canon::Str(text)) => !text.chars().any(odd_char),
        Some(_) => false,
    }
}

/// `store.read_jsonl(pm_learn.path())` when every row is a map whose text
/// fields read the same in both ports; None refuses.
fn pm_rows(store: &Store, root: &Path) -> Option<Vec<Pairs>> {
    let path = root.join("day/pm-edits.jsonl");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let text = store
        .read_text(&path, None, false)
        .ok()?
        .unwrap_or_default();
    if text.chars().any(odd_char) {
        return None;
    }
    let mut out = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let value = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !distinct_keys(&value) {
            return None;
        }
        let Canon::Map(row) = value else {
            return None;
        };
        for key in ["draft", "shown", "body", "saved"] {
            if !pm_text_ok(get(&row, key)) {
                return None;
            }
        }
        if !matches!(get(&row, "day"), None | Some(Canon::Str(_))) {
            return None;
        }
        out.push(row);
    }
    Some(out)
}

/// `store.read_json(pm_learn.resets_path(), {}) or {}`: a map of texts.
fn pm_resets(store: &Store, root: &Path) -> Option<Pairs> {
    let resets = json_map(store, &root.join("day/pm-resets.json"))?;
    resets
        .iter()
        .all(|(_, value)| matches!(value, Canon::Str(_)))
        .then_some(resets)
}

struct PmSignal {
    kind: &'static str,
    source: String,
    effect: String,
}

/// `signals.pm_summary()`, in Python's order.
fn pm_signals(store: &Store, root: &Path) -> Option<Vec<PmSignal>> {
    pm_rows(store, root)?;
    pm_resets(store, root)?;
    let (learned, rename_order) =
        careerbrew_day::pm_learn::rules_with_rename_order(root, None).ok()?;
    let mut out = Vec::new();
    let mut push = |kind, source: &str, effect| {
        out.push(PmSignal {
            kind,
            source: source.to_owned(),
            effect,
        });
    };
    for label in learned["cut"].as_array()? {
        let label = label.as_str()?;
        push(
            "cut",
            label,
            format!("the PM update leaves out the {label} line: you cut it"),
        );
    }
    for old in &rename_order {
        let new = learned["rename"][old].as_str()?;
        push(
            "rename",
            old,
            format!("the PM update writes {old} as {new}: you renamed it"),
        );
    }
    for pair in learned["parts"].as_array()? {
        let label = pair[0].as_str()?;
        let part = pair[1].as_str()?;
        push(
            "part",
            label,
            format!("the PM update leaves {part} out of the {label} line: you cut it"),
        );
    }
    for (hint, days) in learned["added"].as_object()? {
        push(
            "added",
            hint,
            format!("you add {hint} lines the draft misses ({days} days)"),
        );
    }
    Some(out)
}

/// The clock used by signal weights and their saved reset stamps.
fn signal_now(store: &Store) -> Option<i128> {
    let settings = careerbrew_vault::settings::read_settings(store).ok()?;
    let settings = plain_map(&settings)?;
    if !clock_safe(settings) {
        return None;
    }
    match careerbrew_vault::clock::read() {
        Ok(pin) if !pin.is_empty() => pinned_utc(settings).map(|secs| i128::from(secs) * 1_000_000),
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            Some(i128::from(chrono::Utc::now().timestamp_micros()))
        }
        Err(_) => None,
    }
}

/// `isoformat(timespec="seconds")` of a UTC time.
fn utc_iso_seconds(micros: i128) -> Option<String> {
    let secs = i64::try_from(micros.div_euclid(1_000_000)).ok()?;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // The civil date of a day count since the epoch.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    if !(1..=9999).contains(&year) {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    ))
}

/// One inbox row as printed: kind, accepted, dismissed, weight text, and
/// whether it changes what careerbrew does now.
struct InboxRow {
    kind: String,
    source: String,
    run: i64,
    accepted: i64,
    dismissed: i64,
    weight: String,
    lower: bool,
    muted: bool,
    changes: bool,
}

const HIDDEN_EFFECT: &str = "(hidden: run it in your terminal)";

/// `signals.summary`'s effect line for one inbox signal.
fn signal_effect(row: &InboxRow) -> String {
    let (kind, source) = (&row.kind, &row.source);
    let undo = format!(" (undo: careerbrew signals reset {kind} {source})");
    if row.muted {
        format!(
            "no new {kind} questions about {source} for {SIGNAL_MUTE_DAYS} days after you skipped the last {}{undo}",
            row.run
        )
    } else if row.lower {
        format!(
            "{kind} items from {source} rank lower (weight {}){undo}",
            row.weight
        )
    } else {
        "no change yet".to_owned()
    }
}

fn signals(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let action = args.text("action");
    if !matches!(action, None | Some("reset")) {
        return None;
    }
    let show = ctx.terminal()
        || careerbrew_setup::plugins::effective_policy()
            .ok()?
            .get("agent_may_read_business")?
            .as_bool()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    if action == Some("reset") {
        let kind = args.text("kind").filter(|k| !k.is_empty());
        let source = args.text("source").filter(|s| !s.is_empty());
        let (Some(kind), Some(source)) = (kind, source) else {
            return said(
                "reset needs a kind and a source, as `careerbrew signals` names them: careerbrew signals reset plugin plugin:acme\n".to_owned(),
                2,
            );
        };
        return signals_reset(ctx, &store, kind, source, args.flag("json"));
    }
    pin_zoneless_clock(&ctx.root)?;
    let now = signal_now(&store);
    let counts = inbox_counts(&store, &ctx.root, now)?;
    let pm = pm_signals(&store, &ctx.root)?;
    let mut inbox = Vec::new();
    for ((kind, source), c) in &counts {
        if !printable(kind) || (show && !name_line(source)) {
            return None;
        }
        let (value, weight) = signal_weight(c)?;
        let muted = signal_muted(c, now)?;
        inbox.push(InboxRow {
            kind: kind.clone(),
            source: source.clone(),
            run: c.run,
            lower: value < 1.0,
            accepted: c.accepted,
            dismissed: c.dismissed,
            weight,
            muted,
            changes: value < 1.0 || muted,
        });
    }
    make_dirs(&ctx.root, &["day"])?;
    let total = inbox.len() + pm.len();
    let mut out = String::new();
    if args.flag("json") {
        if total == 0 {
            return said("[]\n".to_owned(), 0);
        }
        let mut blocks: Vec<String> = Vec::new();
        for row in &inbox {
            // Where business data shows, `source` keeps its place; hidden,
            // Python moves `source` and `effect` to the end.
            let source = |out: &str| {
                let mut text = String::new();
                crate::render::py_string(out, &mut text);
                text
            };
            if show {
                blocks.push(format!(
                    "  {{\n    \"signal\": \"inbox\",\n    \"kind\": {},\n    \"source\": {},\n    \"accepted\": {},\n    \"dismissed\": {},\n    \"weight\": {},\n    \"muted\": {},\n    \"effect\": {}\n  }}",
                    quoted(&row.kind),
                    source(&row.source),
                    row.accepted,
                    row.dismissed,
                    row.weight,
                    row.muted,
                    source(&signal_effect(row))
                ));
                continue;
            }
            blocks.push(format!(
                "  {{\n    \"signal\": \"inbox\",\n    \"kind\": {},\n    \"accepted\": {},\n    \"dismissed\": {},\n    \"weight\": {},\n    \"muted\": {},\n    \"source\": \"(hidden)\",\n    \"effect\": \"{HIDDEN_EFFECT}\"\n  }}",
                quoted(&row.kind),
                row.accepted,
                row.dismissed,
                row.weight,
                row.muted
            ));
        }
        for row in &pm {
            let source = if show {
                row.source.as_str()
            } else {
                "(hidden)"
            };
            let effect = if show {
                row.effect.as_str()
            } else {
                HIDDEN_EFFECT
            };
            let json_string = |text| {
                let mut out = String::new();
                crate::render::py_string(text, &mut out);
                out
            };
            blocks.push(format!(
                "  {{\n    \"signal\": \"pm\",\n    \"kind\": \"{}\",\n    \"source\": {},\n    \"effect\": {}\n  }}",
                row.kind,
                json_string(source),
                json_string(effect),
            ));
        }
        out.push_str("[\n");
        out.push_str(&blocks.join(",\n"));
        out.push_str("\n]\n");
        // A term such as "false" can also be JSON syntax. Apply the same
        // value-only redaction as project lists, on decoded strings.
        if !terms.is_empty() {
            let mut rows = careerbrew_vault::json_yaml::json_read(&out).ok()?;
            redact_strings(&mut rows, terms);
            out = super::rust20::indented_json_with_finite_floats(&rows)?;
            out.push('\n');
        }
        return said(out, 0);
    }
    if total == 0 {
        return said("no decisions yet: accept, dismiss, or answer items in the inbox (careerbrew day inbox, or Today in the web app)\n".to_owned(), 0);
    }
    let changing = inbox.iter().filter(|row| row.changes).count() + pm.len();
    out.push_str(&format!(
        "{total} signal(s) from your decisions; {changing} change what careerbrew does now\n"
    ));
    for row in &inbox {
        let (source, effect) = if show {
            (row.source.as_str(), signal_effect(row))
        } else {
            ("(hidden)", HIDDEN_EFFECT.to_owned())
        };
        out.push_str(&format!(
            "- {:<12} from {source}: {} accepted, {} dismissed -> {effect}\n",
            row.kind, row.accepted, row.dismissed
        ));
    }
    for row in &pm {
        let effect = if show { &row.effect } else { HIDDEN_EFFECT };
        out.push_str(&format!("- PM update  {effect}\n"));
    }
    said(out, 0)
}

/// How many edit rows have a draft line with this label (`pm_learn.reset`).
fn pm_label_days(rows: &[Pairs], key: &str) -> usize {
    rows.iter()
        .filter(|row| {
            let draft = match get(row, "draft") {
                Some(Canon::Str(text)) => text.as_str(),
                _ => "",
            };
            draft
                .split('\n')
                .filter(|line| !line.trim().is_empty())
                .any(|line| {
                    let (label, _) = careerbrew_day::pm_learn::split(line);
                    careerbrew_day::pm_learn::norm(&label) == key
                })
        })
        .count()
}

/// `signals.reset(kind, source)` and its line in either home.
fn signals_reset(
    ctx: &Ctx,
    store: &Store,
    kind: &str,
    source: &str,
    json: bool,
) -> Option<Outcome> {
    let pm = SIGNAL_PM_KINDS.contains(&kind);
    let pm_label =
        pm && super::unowned::utf8_stdout() && !source.chars().any(|ch| odd_char(ch) || ch == '\n');
    if !printable(kind) || !(name_line(source) || pm_label) {
        return None;
    }
    let now = signal_now(store)?;
    let stamp = utc_iso_seconds(now)?;
    if pm {
        let rows = pm_rows(store, &ctx.root)?;
        let key = careerbrew_day::pm_learn::norm(source);
        let had = i64::try_from(pm_label_days(&rows, &key)).ok()?;
        let path = ctx.root.join("day/pm-resets.json");
        let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
        let mut data = pm_resets(store, &ctx.root)?;
        if had == 0 {
            return cli_error(
                ctx,
                "signals",
                "valueerror",
                &format!("no PM lesson for {source} (see: careerbrew signals)"),
            );
        }
        data.retain(|(k, _)| !matches!(k, Canon::Str(k) if *k == key));
        data.push((Canon::Str(key), Canon::Str(stamp)));
        if store
            .prepare_write_key()
            .and_then(|()| store.write_json(&path, &Canon::Map(data)))
            .is_err()
        {
            return said("error: could not save the PM signal reset\n".to_owned(), 2);
        }
        return signals_reset_done(ctx, kind, source, had, true, json);
    }
    let path = ctx.root.join("day/signal-resets.json");
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    let counts = inbox_counts(store, &ctx.root, Some(now))?;
    let mut resets = signal_resets(store, &ctx.root)?;
    let Some((_, had)) = counts.iter().find(|((k, s), _)| k == kind && s == source) else {
        return cli_error(
            ctx,
            "signals",
            "valueerror",
            &format!("no signal for {kind} from {source} (see: careerbrew signals)"),
        );
    };
    let n = had.accepted + had.dismissed;
    let joined = format!("{kind}|{source}");
    resets.retain(|(k, _)| *k != joined);
    resets.push((joined, stamp));
    let map = Canon::Map(
        resets
            .into_iter()
            .map(|(k, v)| (Canon::Str(k), Canon::Str(v)))
            .collect(),
    );
    let top = Canon::Map(vec![(Canon::Str("resets".to_owned()), map)]);
    if store
        .prepare_write_key()
        .and_then(|()| store.write_json(&path, &top))
        .is_err()
    {
        return said(
            "error: could not save the inbox signal reset\n".to_owned(),
            2,
        );
    }
    signals_reset_done(ctx, kind, source, n, false, json)
}

fn signals_reset_done(
    ctx: &Ctx,
    kind: &str,
    source: &str,
    n: i64,
    pm: bool,
    json: bool,
) -> Option<Outcome> {
    emit_json(
        ctx,
        "signals.reset",
        &[("count", n.to_string()), ("status", quoted("ok"))],
    );
    if json {
        let reply = serde_json::json!({"status": "ok", "count": n});
        return said(format!("{reply}\n"), 0);
    }
    let tail = if pm {
        "the PM update writes that line as generated again"
    } else {
        "its weight is 1.0 again and its questions come back"
    };
    said(
        format!("{kind} {source}: {n} decision(s) forgotten; {tail}\n"),
        0,
    )
}

// ---------- telemetry (wave 9) ----------

const TELEMETRY_WHAT: &str = "the event name, the command, ok or error, the error class, durations and counts, the careerbrew version, your OS and CPU type, and a random install id";
const TELEMETRY_NEVER: &str = "content, titles, names, paths, arguments, the host name, or the user name; no IP-based location, no person profile";
const TELEMETRY_WHERE: &str =
    "PostHog EU (eu.i.posthog.com); the maintainer reads only totals and medians";
const TELEMETRY_NO_KEY: &str = "no key: set one with `careerbrew secret set posthog_key`";
const TELEMETRY_ENDPOINT: &str = "https://eu.i.posthog.com/batch/";

/// An environment value in printable ASCII, where Python's `str.strip`
/// and a space trim agree; None refuses (another value, or not UTF-8).
fn env_plain(key: &str) -> Option<Option<String>> {
    match std::env::var(key) {
        Ok(value) => printable(&value).then_some(Some(value)),
        Err(std::env::VarError::NotPresent) => Some(None),
        Err(_) => None,
    }
}

/// `telemetry.env_off()`: the switch that is set, or "".
pub(super) fn telemetry_env_off() -> Option<&'static str> {
    let dnt = env_plain("DO_NOT_TRACK")?;
    if dnt
        .as_deref()
        .is_some_and(|value| !matches!(value.trim_matches(' '), "" | "0"))
    {
        return Some("DO_NOT_TRACK is set");
    }
    let switch = env_plain("CAREERBREW_TELEMETRY")?;
    if switch
        .as_deref()
        .is_some_and(|value| value.trim_matches(' ') == "0")
    {
        return Some("CAREERBREW_TELEMETRY=0 is set");
    }
    if std::env::var_os("CI").is_some() {
        return Some("CI is set");
    }
    Some("")
}

/// `telemetry.resolve_key()` from `CAREERBREW_POSTHOG_KEY`: whether it
/// holds a key, and its source. None when the variable is unset (Python
/// then asks the Keychain, a subprocess) or is not UTF-8.
pub(super) fn telemetry_key() -> Option<(bool, &'static str)> {
    let value = std::env::var_os("CAREERBREW_POSTHOG_KEY")?;
    let value = value.to_str()?;
    // `re.match(r"^phc_[A-Za-z0-9]+$")`: `$` also matches before one final
    // line break.
    let body = value.strip_suffix('\n').unwrap_or(value);
    let ok = body
        .strip_prefix("phc_")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()));
    Some(if ok { (true, "env") } else { (false, "none") })
}

/// A data file read as YAML; `Null` when nothing is there.
fn yaml_or_null(store: &Store, path: &Path) -> Option<Canon> {
    if absent(path) {
        return Some(Canon::Null);
    }
    store.read_yaml(path, Canon::Null, false).ok()
}

/// Let Python stamp a saved yes only when PostHog is available.
fn telemetry_consent(restricted: bool, settings: &Pairs, state: &Pairs) -> Option<&'static str> {
    if careerbrew_web::consent::says_no(settings) {
        return Some("no");
    }
    if matches!(get(settings, "telemetry_consent"), Some(Canon::Str(answer)) if answer == "yes") {
        return (restricted || get(state, "telemetry_consent_time").is_some_and(truthy))
            .then_some("yes");
    }
    Some(if restricted { "no" } else { "unset" })
}

fn plugin_forbids_telemetry() -> Option<bool> {
    let installed = careerbrew_setup::redaction::installed()?;
    Some(installed.iter().any(|plugin| {
        plugin
            .manifest
            .get("policy")
            .and_then(|policy| policy.get("telemetry"))
            == Some(&serde_json::Value::Bool(false))
    }))
}

/// Check consent and policy before any request to the configured endpoint.
fn telemetry_blocked(refusal: Option<&'static str>, consent: &str) -> Option<String> {
    let off = telemetry_env_off()?;
    if !off.is_empty() {
        return Some(off.to_owned());
    }
    if plugin_sink_named() == Some(true) {
        return Some(SINK_SET.to_owned());
    }
    if let Some(why) = refusal {
        return Some(why.to_owned());
    }
    if plugin_forbids_telemetry()? {
        return Some("a plugin policy forbids telemetry on this machine".to_owned());
    }
    match consent {
        "no" => return Some("you said no; turn on: careerbrew telemetry on".to_owned()),
        "yes" => {}
        _ => return Some("not answered yet; turn on: careerbrew telemetry on".to_owned()),
    }
    let Some(host) = telemetry_host(&telemetry_endpoint()?) else {
        return Some("the telemetry endpoint is not a valid address".to_owned());
    };
    let hosts = careerbrew_sources::allowed_hosts().ok()?;
    Some(
        if careerbrew_sources::http::host_allowed(&host, hosts.as_deref()) {
            String::new()
        } else {
            format!("{UNLISTED_HOST}{host}")
        },
    )
}

const UNLISTED_HOST: &str = "the plugin policy allowed_hosts does not list ";
const UNREADABLE_SINK: &str =
    "the plugin policy is unreadable, so telemetry stays off (fix: careerbrew plugin verify)";

fn telemetry_host(endpoint: &str) -> Option<String> {
    let host = careerbrew_sources::http::parse_url(endpoint).ok()?.host;
    if let Some(bracketed) = host.strip_prefix('[') {
        let (literal, suffix) = bracketed.split_once(']')?;
        if !suffix.is_empty()
            && !suffix.strip_prefix(':').is_some_and(|port| {
                port.is_empty()
                    || port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
            })
        {
            return None;
        }
        let (address, scope) = literal
            .split_once('%')
            .map_or((literal, None), |(address, scope)| (address, Some(scope)));
        return (address.parse::<std::net::Ipv6Addr>().is_ok()
            && scope.is_none_or(|scope| !scope.is_empty() && !scope.contains('%')))
        .then(|| literal.to_owned());
    }
    if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return host.parse::<std::net::Ipv4Addr>().ok().map(|_| host);
    }
    let dns = host.strip_suffix('.').unwrap_or(&host);
    (dns.len() <= 253
        && dns.split('.').all(|label| {
            let bytes = label.as_bytes();
            bytes.len() <= 63
                && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
                && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
                && bytes
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        }))
    .then_some(host)
}

/// A state value printed with `or <fallback>`: a text, or a falsy value.
fn state_text(state: &Pairs, key: &str, fallback: &str) -> Option<String> {
    match get(state, key) {
        None => Some(fallback.to_owned()),
        Some(value) if !truthy(value) => Some(fallback.to_owned()),
        Some(Canon::Str(text)) if printable(text) => Some(text.clone()),
        Some(_) => None,
    }
}

/// The Keychain half of `telemetry.resolve_key()`, for a run with no
/// variable: whether it holds a key, and whether the entry was missing
/// (Python then logs `secret.missing`). None hands over.
pub(super) fn telemetry_keychain_key() -> Option<(bool, bool)> {
    match careerbrew_sources::transport::secret("keychain:posthog_key") {
        Ok(value) => {
            // `$` also takes one final line break, as in `telemetry_key`.
            let body = value.strip_suffix('\n').unwrap_or(&value);
            let ok = body.strip_prefix("phc_").is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric())
            });
            Some((ok, false))
        }
        Err(error) => match error.class {
            "MissingSecretError" => Some((false, true)),
            // A policy that forbids the backend, or no `security` tool.
            "SecretError" | "OSError" => Some((false, false)),
            _ => None,
        },
    }
}

/// `uuid.uuid4().hex`.
pub(super) fn random_install_id() -> Option<String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

const TELEMETRY_UNREADABLE: &str = "Telemetry cannot read its files here, so check machine.yaml, settings.yaml and telemetry.json, then run the command again.";

/// Damaged telemetry input: one sentence instead of a hand-over. A profile
/// whose redaction terms cannot be read keeps its own path.
fn telemetry_or_refuse(ctx: &Ctx, run: impl Fn(&Ctx) -> Option<Outcome>) -> Option<Outcome> {
    ctx.say_terms()?;
    run(ctx).or_else(|| {
        Some(Outcome {
            stdout: format!("error: {TELEMETRY_UNREADABLE}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        })
    })
}

/// `telemetry.endpoint()`: the collector, or the override.
fn telemetry_endpoint() -> Option<String> {
    let Some(url) = std::env::var_os("CAREERBREW_TELEMETRY_URL") else {
        return Some(TELEMETRY_ENDPOINT.to_owned());
    };
    Some(format!("{}/batch/", url.to_str()?.trim_end_matches('/')))
}

const UNLISTED_COLLECTOR: &str =
    "the corporate telemetry host must be listed by name in the plugin policy allowed_hosts";

/// `_destination_block`: a corporate machine may still use its own,
/// non-PostHog collector, when the plugin policy lists that exact host.
pub(super) fn destination_refusal(ctx: &Ctx) -> Option<Option<&'static str>> {
    let refusal = posthog_refusal(ctx)?;
    if refusal != Some(CORPORATE_POSTHOG_REFUSAL) || posthog_destination("CAREERBREW_TELEMETRY_URL")
    {
        return Some(refusal);
    }
    Some(corporate_collector_refusal(&telemetry_endpoint()?))
}

/// The exact-host rule of a corporate machine. The general host check also
/// allows subdomains and loopback, which is too much here.
fn corporate_collector_refusal(url: &str) -> Option<&'static str> {
    // A host that does not decode to ASCII matches no listed name here.
    let host = careerbrew_voice::models::hostname(url)
        .and_then(|host| careerbrew_web::acts::unquote(&host))
        .filter(|host| host.is_ascii())
        .map(|host| host.to_ascii_lowercase().trim_end_matches('.').to_owned());
    let Some(host) = host.filter(|host| !host.is_empty()) else {
        return Some(UNLISTED_COLLECTOR);
    };
    if host == "posthog.com" || host.ends_with(".posthog.com") {
        return Some(CORPORATE_POSTHOG_REFUSAL);
    }
    let Ok(policy) = careerbrew_setup::plugins::effective_policy() else {
        return Some(super::rust02::POLICY_ERROR);
    };
    let listed = careerbrew_sources::field(&policy, "allowed_hosts")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|hosts| hosts.iter().any(|h| h.as_str() == Some(host.as_str())));
    (!listed).then_some(UNLISTED_COLLECTOR)
}

/// `consent()`: with no saved answer a corporate machine is a no, also
/// when its own collector may be used.
fn role_consent(ctx: &Ctx, consent: &'static str) -> Option<&'static str> {
    Some(if consent == "unset" && posthog_refusal(ctx)?.is_some() {
        "no"
    } else {
        consent
    })
}

/// Each event not sent yet with the log offset after its line, and the
/// offset after the last whole line.
type Pending = (Vec<(serde_json::Value, usize)>, usize);

/// `telemetry.pending()`: the events after the cursor that may leave,
/// stamped after the yes and within the backlog days.
fn pending_events(state: &Pairs, log: &Path, install: &str) -> Option<Pending> {
    let offset = match get(state, "offset") {
        Some(Canon::Int(n)) => n.to_string().parse::<usize>().unwrap_or(0),
        Some(Canon::Bool(yes)) => usize::from(*yes),
        _ => 0,
    };
    let none = Some((Vec::new(), offset));
    let Some(Canon::Str(yes)) = get(state, "telemetry_consent_time").filter(|v| truthy(v)) else {
        return none;
    };
    use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
    let mut file = match std::fs::File::open(log) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return none,
        Err(_) => return None,
    };
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let mut end = if offset > len { 0 } else { offset };
    if end == len {
        return Some((Vec::new(), end));
    }
    file.seek(SeekFrom::Start(end as u64)).ok()?;
    let mut reader = BufReader::new(file.take((len - end) as u64));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let cap = crate::events::stamp(now.saturating_sub(30 * 24 * 60 * 60));
    let since = yes.as_str().max(cap.as_str());
    let mut out = std::collections::VecDeque::new();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        reader.read_until(b'\n', &mut bytes).ok()?;
        let line = bytes.as_slice();
        if !line.ends_with(b"\n") {
            break;
        }
        end += line.len();
        let row = serde_json::from_slice::<serde_json::Value>(line)
            .ok()
            .or_else(|| {
                let parsed =
                    careerbrew_vault::json_yaml::json_read(std::str::from_utf8(line).ok()?).ok()?;
                Some(careerbrew_setup::value::from_canon(&parsed))
            });
        if let Some(row) = row {
            let event = careerbrew_reports::telemetry::to_event(&row, install, since);
            if !event.is_null() {
                if out.len() == 2000 {
                    out.pop_front();
                }
                out.push_back((event, end));
            }
        }
    }
    Some((out.into(), end))
}

/// `json.dumps(value, indent=1, sort_keys=True)` input.
fn sorted_json(value: &serde_json::Value) -> crate::registry::Json {
    use crate::registry::Json;
    match value {
        serde_json::Value::Null => Json::Null,
        serde_json::Value::Bool(yes) => Json::Bool(*yes),
        serde_json::Value::Number(n) => Json::Number(n.to_string()),
        serde_json::Value::String(text) => Json::Str(text.clone()),
        serde_json::Value::Array(items) => Json::Array(items.iter().map(sorted_json).collect()),
        serde_json::Value::Object(map) => {
            let mut pairs: Vec<(String, Json)> = map
                .iter()
                .map(|(key, value)| (key.clone(), sorted_json(value)))
                .collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            Json::Object(pairs)
        }
    }
}

/// `json.dumps` separators, `", "` and `": "`, for the request body.
fn spaced_json(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(spaced_json).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(map) => {
            let pairs: Vec<String> = map
                .iter()
                .map(|(key, value)| {
                    let key = Value::String(key.clone());
                    format!("{key}: {}", spaced_json(value))
                })
                .collect();
            format!("{{{}}}", pairs.join(", "))
        }
        other => other.to_string(),
    }
}

const SINK_SET: &str =
    "a plugin telemetry sink is set; careerbrew sends nothing to PostHog while it is set";

/// `_plugin_sink_guard`: an installed plugin names a sink other than PostHog.
fn plugin_sink_named() -> Option<bool> {
    Some(
        careerbrew_setup::redaction::installed()?
            .iter()
            .filter_map(|plugin| plugin.manifest.get("policy")?.get("telemetry_sink"))
            .any(|sink| sink.get("kind").and_then(|kind| kind.as_str()) != Some("posthog")),
    )
}

/// The PostHog half of `telemetry send`; a company sink ran before this.
pub(super) fn telemetry_send(ctx: &Ctx, dry: bool, json_only: bool) -> Option<Outcome> {
    telemetry_or_refuse(ctx, |ctx| send_of(ctx, dry, json_only, None))
}

/// The daily send brings its resolved key and original deadline.
fn send_of(
    ctx: &Ctx,
    dry: bool,
    json_only: bool,
    daily: Option<(String, std::time::Instant)>,
) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let done = |stdout: String, code: i32| {
        let out = Outcome {
            stdout,
            stderr: String::new(),
            code,
            emit_event: true,
        };
        super::said(out, &terms, Said::Lines)
    };
    let off = telemetry_env_off()?;
    if !dry && !off.is_empty() {
        return done(format!("nothing sent: {off}\n"), 0);
    }
    let endpoint = telemetry_endpoint()?;
    let vault = vault_context()?;
    let store = vault.store();
    let settings = stored_settings(&store)?;
    let settings = plain_map(&settings)?.clone();
    let path = ctx.root.join("telemetry.json");
    let log = ctx.root.join("logs/events.jsonl");
    let mut state = telemetry_state(&store, &path)?;
    let refusal = destination_refusal(ctx)?;
    let stamp = refusal.is_none()
        && matches!(get(&settings, "telemetry_consent"), Some(Canon::Str(a)) if a == "yes")
        && !get(&state, "telemetry_consent_time").is_some_and(truthy);
    let consent = telemetry_consent(refusal.is_some() || stamp, &settings, &state)?;
    let consent = role_consent(ctx, consent)?;
    let blocked = telemetry_blocked(refusal, consent)?;
    if stamp {
        make_dirs(&ctx.root, &["logs"])?;
        accept_consent(&store, &path)?;
        state = telemetry_state(&store, &path)?;
    }
    let miss = |missing: bool| {
        if missing {
            emit(ctx, "secret.missing", &[("source_kind", "keychain")]);
        }
    };
    // `install_id()`: only a log with a yes needs one.
    let needs_id = log.exists() && get(&state, "telemetry_consent_time").is_some_and(truthy);
    let install = match get(&state, "install_id") {
        Some(Canon::Str(id))
            if id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            id.clone()
        }
        _ => random_install_id()?,
    };
    let save = |name: &str, value: Canon| -> Option<()> {
        let mut state = telemetry_state(&store, &path)?;
        put(&mut state, name, value);
        store
            .write_json_if_changed(&path, &Canon::Map(state))
            .ok()?;
        Some(())
    };
    let keep_id = || -> Option<()> {
        if needs_id && get(&state, "install_id") != Some(&Canon::Str(install.clone())) {
            save("install_id", Canon::Str(install.clone()))?;
        }
        Some(())
    };
    if dry {
        let (items, _) = pending_events(&state, &log, &install)?;
        let (key, missing) = if blocked.is_empty() {
            send_key(None)?
        } else {
            (None, false)
        };
        keep_id()?;
        miss(missing);
        let batch: Vec<_> = items.iter().take(500).map(|(e, _)| e.clone()).collect();
        let why = if !blocked.is_empty() {
            blocked
        } else if key.is_none() {
            TELEMETRY_NO_KEY.to_owned()
        } else {
            "on".to_owned()
        };
        let preview = serde_json::json!({
            "url": endpoint,
            "body": {"api_key": "<posthog_key>", "batch": batch},
            "events_pending": items.len(),
            "would_send": why == "on",
            "why": why,
        });
        let mut text = crate::render::py_dumps(&sorted_json(&preview));
        text.push('\n');
        if !json_only {
            text.push_str("dry run: nothing sent\n");
        }
        return Some(Outcome {
            stdout: text,
            stderr: String::new(),
            code: 0,
            emit_event: true,
        });
    }
    if !blocked.is_empty() {
        return done(format!("nothing sent: {blocked}\n"), 0);
    }
    let (key, deadline) = if let Some((key, end)) = daily {
        (key, Some(end))
    } else {
        let (key, missing) = send_key(None)?;
        let Some(key) = key else {
            miss(missing);
            return done(format!("nothing sent: {TELEMETRY_NO_KEY}\n"), 0);
        };
        (key, None)
    };
    let lock = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(ctx.root.join("telemetry.lock"))
        .ok()?;
    if lock.try_lock().is_err() {
        return done("nothing sent: another send is running\n".into(), 0);
    }
    // Python's gate, read again: an answer or a plugin can change mid-send.
    let gate = || -> Option<String> {
        let settings = stored_settings(&store)?;
        let state = telemetry_state(&store, &path)?;
        if plugin_sink_named()? {
            return Some(SINK_SET.to_owned());
        }
        let refusal = destination_refusal(ctx)?;
        let consent = telemetry_consent(refusal.is_some(), plain_map(&settings)?, &state)?;
        telemetry_blocked(refusal, role_consent(ctx, consent)?)
    };
    let stop = |why: String| done(format!("nothing sent: {why}\n"), 0);
    // Read under the lock: a send that just ended has moved the cursor.
    let state = telemetry_state(&store, &path)?;
    let (items, end) = pending_events(&state, &log, &install)?;
    let mut seen = careerbrew_web::consent::cursor(&state, "telemetry_consent_time");
    let mut move_to = |offset: usize| -> Option<()> {
        let time = "telemetry_consent_time";
        let offset = offset as u64;
        careerbrew_web::consent::move_cursor(&store, &ctx.root, &path, time, &seen, offset)?;
        seen.1 = Some(Canon::Int(offset.into()));
        Some(())
    };
    keep_id()?;
    let why = gate()?;
    if !why.is_empty() {
        return stop(why);
    }
    let hosts = careerbrew_sources::allowed_hosts().ok()?;
    let transport = careerbrew_sources::transport::Transport::from_env();
    let agent = [("User-Agent", format!("careerbrew/{}", events::version()))];
    let fail = |name: &str| {
        emit(
            ctx,
            "telemetry.send",
            &[
                ("status", "fail"),
                ("error", &name.to_ascii_lowercase()),
                ("story", "us-89"),
            ],
        );
        done(
            format!("send failed ({name}); the events stay queued for the next send\n"),
            1,
        )
    };
    let mut sent = 0;
    for (index, chunk) in items.chunks(500).enumerate() {
        let batch: Vec<_> = chunk.iter().map(|(e, _)| e.clone()).collect();
        let body = spaced_json(&serde_json::json!({"api_key": key, "batch": batch}));
        match gate() {
            Some(why) if why.is_empty() => {}
            Some(why) => return stop(why),
            None => return fail("OSError"),
        }
        let wait = deadline.map_or(std::time::Duration::from_secs(10), |end| {
            end.saturating_duration_since(std::time::Instant::now())
        });
        if wait.is_zero() {
            break;
        }
        let posted =
            transport
                .within(wait)
                .post_collector(&endpoint, &agent, &body, hosts.as_deref());
        if let Err(error) = posted {
            return fail(if error.http_error_status().is_some() {
                "HTTPError"
            } else {
                "URLError"
            });
        }
        sent += chunk.len();
        // The cursor moves only after a 2xx answer.
        let last = (index + 1) * 500 >= items.len();
        let offset = if last { end } else { chunk[chunk.len() - 1].1 };
        if move_to(offset).is_none() {
            return fail("OSError");
        }
    }
    let day = super::rust18::py_now(ctx)
        .map(|at| at.date_naive().to_string())
        .unwrap_or_else(|| chrono::Local::now().date_naive().to_string());
    if (items.is_empty() && move_to(end).is_none())
        || save("last_send_day", Canon::Str(day)).is_none()
    {
        return fail("OSError");
    }
    emit_json(
        ctx,
        "telemetry.send",
        &[
            ("count", sent.to_string()),
            ("status", quoted("ok")),
            ("story", quoted("us-89")),
        ],
    );
    done(format!("sent {sent} event(s)\n"), 0)
}

/// `telemetry.resolve_key()`: a valid key, and whether the Keychain entry is
/// missing.
fn send_key(deadline: Option<std::time::Instant>) -> Option<(Option<String>, bool)> {
    let value = match std::env::var("CAREERBREW_POSTHOG_KEY") {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => match deadline {
            Some(end) => careerbrew_sources::transport::secret_within(
                "keychain:posthog_key",
                end.checked_duration_since(std::time::Instant::now())?,
            ),
            None => careerbrew_sources::transport::secret("keychain:posthog_key"),
        },
        Err(std::env::VarError::NotUnicode(_)) => return None,
    };
    let (value, missing) = match value {
        Ok(value) => (value, false),
        Err(error) if error.class == "MissingSecretError" => (String::new(), true),
        Err(error) if matches!(error.class, "SecretError" | "OSError") => (String::new(), false),
        Err(_) => return None,
    };
    let body = value.strip_suffix('\n').unwrap_or(&value);
    let ok = body
        .strip_prefix("phc_")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()));
    Some((ok.then_some(value), missing))
}

/// `telemetry.maybe_send()`: at most one try a day, only after a yes and with
/// a key, three seconds in all. It never fails the command.
pub(super) fn daily_send(ctx: &Ctx) {
    let _ = heed_no(ctx);
    let _ = daily(ctx);
}

/// A no typed by hand runs no save step, so each command takes the step for
/// a saved no, as `maybe_send` does (#2115).
fn heed_no(ctx: &Ctx) -> Option<()> {
    let vault = vault_context()?;
    let store = vault.store();
    let says_no = || {
        let settings = editable_settings(&ctx.root, &store)?;
        Some(careerbrew_web::consent::says_no(&settings))
    };
    if says_no()? {
        let path = ctx.root.join("settings.yaml");
        let lock = careerbrew_vault::lock::lock_path(&path);
        // A busy lock never holds up a command: the next one takes the step.
        careerbrew_vault::lock::try_with_exact_lock(&lock, || {
            if says_no()? {
                let save = || true;
                careerbrew_web::consent::around(&store, &ctx.root, "no", "", false, save).ok()?;
            }
            Some(())
        })
        .ok()???;
    }
    Some(())
}

fn daily(ctx: &Ctx) -> Option<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    if !telemetry_env_off()?.is_empty() {
        return None;
    }
    let vault = vault_context()?;
    let store = vault.store();
    let now = super::rust18::py_now(ctx)
        .map(|at| at.date_naive())
        .unwrap_or_else(|| chrono::Local::now().date_naive());
    let path = ctx.root.join("telemetry.json");
    let state = telemetry_state(&store, &path)?;
    let today = now.to_string();
    if matches!(get(&state, "last_attempt_day"), Some(Canon::Str(day)) if *day == today) {
        return None;
    }
    // As `blocked()`: a plugin sink stops the send before the first write.
    if plugin_sink_named()? {
        return None;
    }
    let settings = stored_settings(&store)?;
    let settings = plain_map(&settings)?;
    let refusal = destination_refusal(ctx)?;
    // Python's blocked() checks plugin policy before consent() stamps a yes.
    if refusal.is_none()
        && matches!(get(settings, "telemetry_consent"), Some(Canon::Str(a)) if a == "yes")
        && !get(&state, "telemetry_consent_time").is_some_and(truthy)
    {
        if plugin_forbids_telemetry()? {
            return None;
        }
        make_dirs(&ctx.root, &["logs"])?;
        accept_consent(&store, &path)?;
    }
    let state = telemetry_state(&store, &path)?;
    let consent = telemetry_consent(refusal.is_some(), settings, &state)?;
    if !telemetry_blocked(refusal, role_consent(ctx, consent)?)?.is_empty() {
        return None;
    }
    let patch = |name: &str, value: String| -> Option<()> {
        let mut state = telemetry_state(&store, &path)?;
        put(&mut state, name, Canon::Str(value));
        store
            .write_json_if_changed(&path, &Canon::Map(state))
            .ok()?;
        Some(())
    };
    patch("last_attempt_day", today)?;
    let (key, missing) = send_key(Some(deadline))?;
    if missing {
        emit(ctx, "secret.missing", &[("source_kind", "keychain")]);
    }
    let key = key?;
    if std::time::Instant::now() >= deadline {
        return None;
    }
    // `_record_upgrade`: the first version seen is only the baseline.
    let version = events::version();
    let release = |text: &str| {
        let parts: Vec<&str> = text.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    };
    let seen = match get(&state, "last_version") {
        Some(Canon::Str(seen)) => Some(seen.clone()),
        _ => None,
    };
    if seen.as_deref() != Some(version) && release(version) {
        if let Some(seen) = seen.filter(|seen| release(seen)) {
            emit_json(
                ctx,
                "careerbrew.upgrade",
                &[("from_version", quoted(&seen)), ("story", quoted("us-89"))],
            );
        }
        patch("last_version", version.to_owned())?;
    }
    record_week(ctx, &vault, &state, &patch);
    send_of(ctx, false, false, Some((key, deadline)))?;
    Some(())
}

/// `_record_week`: the counts of the last finished ISO week, once, and only
/// for a whole week after the current yes. A count that cannot be read is
/// left out.
fn record_week(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    state: &Pairs,
    patch: &dyn Fn(&str, String) -> Option<()>,
) -> Option<()> {
    use careerbrew_reports::review::{Clock, Reader};
    use chrono::{Datelike, Duration};
    if !ctx.env.caps.events_on {
        return None;
    }
    let clock = Clock::now(&ctx.root)?;
    let today = clock.date();
    let start = today - Duration::days(i64::from(today.weekday().num_days_from_monday()) + 7);
    let end = start + Duration::days(7);
    let week = format!(
        "{}-W{:02}",
        start.iso_week().year(),
        start.iso_week().week()
    );
    if matches!(get(state, "week_recorded"), Some(Canon::Str(done)) if *done == week) {
        return None;
    }
    let Some(Canon::Str(yes)) = get(state, "telemetry_consent_time") else {
        return None;
    };
    let accepted = careerbrew_vault::clock::aware_at(yes)?;
    // The offset of that Monday: today's can be another one after a clock change.
    let Clock { local, .. } = clock;
    let monday = careerbrew_memory::memory_sync::local_naive(local, start.and_hms_opt(0, 0, 0)?)?;
    if monday < accepted {
        return None;
    }
    let reader = Reader {
        store: vault.store(),
        root: ctx.root.clone(),
    };
    let text = |row: &[(Canon, Canon)], name: &str| -> Option<String> {
        row.iter().find_map(|(key, value)| match (key, value) {
            (Canon::Str(key), Canon::Str(value)) if key == name => Some(value.clone()),
            _ => None,
        })
    };
    let in_week = |row: &Pairs, name: &str| {
        text(row, name)
            .and_then(|stamp| clock.local_day(&stamp).ok().flatten())
            .is_some_and(|day| start <= day && day < end)
    };
    let rows = |rel: &str| reader.rows(&reader.path(rel));
    let mut active = std::collections::BTreeSet::new();
    let days = reader
        .visit_events(0, |row| {
            if text(row, "event").as_deref() == Some("cli.run")
                && text(row, "command").is_some_and(|command| {
                    careerbrew_reports::allowlists::USER_COMMANDS.contains(&command.as_str())
                })
            {
                if let Some(day) = text(row, "ts")
                    .and_then(|ts| clock.local_day(&ts).ok().flatten())
                    .filter(|day| start <= *day && *day < end)
                {
                    active.insert(day);
                }
            }
            Some(())
        })
        .map(|_| active.len());
    let cards = rows("tutor/card-reviews.jsonl")
        .map(|rows| rows.iter().filter(|row| in_week(row, "at")).count());
    let exercises = rows("tutor/exercise-attempts.jsonl").map(|rows| {
        rows.iter()
            .filter(|row| get(row, "correct").is_some_and(truthy) && in_week(row, "at"))
            .filter_map(|row| text(row, "exercise"))
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    });
    let work_days = std::fs::read_dir(ctx.root.join("day")).map_or(0, |entries| {
        let (from, to) = (start.to_string(), end.to_string());
        entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter_map(|name| {
                Some(
                    name.strip_prefix("work-")?
                        .strip_suffix(".json")?
                        .to_owned(),
                )
            })
            .filter(|day| day.len() == 10 && *day >= from && *day < to)
            .count()
    });
    let evidence = rows("work/evidence.jsonl")
        .map(|rows| rows.iter().filter(|row| in_week(row, "at")).count());
    let mut fields = vec![("story", quoted("us-89"))];
    let counts = [
        ("days_active", days),
        ("cards_reviewed", cards),
        ("exercises_solved", exercises),
        ("work_days_started", Some(work_days)),
        ("evidence_items", evidence),
    ];
    for (name, count) in counts {
        if let Some(count) = count {
            fields.push((name, count.to_string()));
        }
    }
    emit_json(ctx, "careerbrew.week", &fields);
    patch("week_recorded", week)
}

/// Python's `telemetry.brief()`: the checkup's one line. It writes nothing:
/// no install id, no consent time and no log row. An agent may publish the
/// line, so it holds no host name and no free text of a record. None: a record
/// that Python reads another way.
pub(super) fn brief_line(ctx: &Ctx) -> Option<String> {
    let vault = vault_context()?;
    let store = vault.store();
    let settings = stored_settings(&store)?;
    let settings = plain_map(&settings)?;
    let state = telemetry_state(&store, &ctx.root.join("telemetry.json"))?;
    if telemetry_env_off()?.is_empty() && plugin_sink_named().is_none() {
        return Some(format!("telemetry: off ({UNREADABLE_SINK})"));
    }
    let refusal = destination_refusal(ctx)?;
    // A yes with no time yet is still a yes, and nothing is pending before one.
    let timeless = matches!(get(settings, "telemetry_consent"), Some(Canon::Str(a)) if a == "yes")
        && !get(&state, "telemetry_consent_time").is_some_and(truthy);
    let consent = telemetry_consent(refusal.is_some() || timeless, settings, &state)?;
    let consent = role_consent(ctx, consent)?;
    let mut why = telemetry_blocked(refusal, consent)?;
    let on = why.is_empty() && {
        let from_env = std::env::var_os("CAREERBREW_POSTHOG_KEY").is_some();
        if from_env {
            telemetry_key()?.0
        } else {
            telemetry_keychain_key()?.0
        }
    };
    if why.is_empty() {
        why = if on { "on" } else { TELEMETRY_NO_KEY }.to_owned();
    }
    if why.starts_with(UNLISTED_HOST) {
        why = format!("{UNLISTED_HOST}the telemetry host");
    }
    match get(&state, "offset") {
        None | Some(Canon::Int(_) | Canon::Bool(_)) => {}
        Some(value) if !truthy(value) => {}
        Some(_) => return None,
    }
    let waiting = match get(&state, "install_id") {
        Some(Canon::Str(id)) if !id.is_empty() => {
            let log = ctx.root.join("logs").join("events.jsonl");
            pending_events(&state, &log, id)?.0.len()
        }
        Some(value) if truthy(value) => return None,
        _ => 0,
    };
    let last = match get(&state, "last_send_day") {
        Some(Canon::Str(day)) if is_day(day) => day.as_str(),
        Some(value) if truthy(value) => "unknown",
        _ => "never",
    };
    Some(format!(
        "telemetry: {} ({why}); answer: {consent}; pending: {waiting} event(s); last send: {last}",
        if on { "on" } else { "off" }
    ))
}

/// True for a day written as `2026-01-31`.
fn is_day(text: &str) -> bool {
    text.len() == 10 && chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok()
}

/// `telemetry status`. It writes a random install id when none is saved.
/// Refuses when Python would write a consent time, parse an endpoint
/// override, or count pending events from the log, its own
/// `secret.missing` rows included.
fn telemetry_status(ctx: &Ctx) -> Option<Outcome> {
    telemetry_or_refuse(ctx, status_of)
}

fn status_of(ctx: &Ctx) -> Option<Outcome> {
    let from_env = std::env::var_os("CAREERBREW_POSTHOG_KEY").is_some();
    let endpoint = telemetry_endpoint()?;
    let vault = vault_context()?;
    let store = vault.store();
    let settings = stored_settings(&store)?;
    let settings = plain_map(&settings)?.clone();
    let path = ctx.root.join("telemetry.json");
    let mut state = telemetry_state(&store, &path)?;
    let refusal = destination_refusal(ctx)?;
    // A yes saved with `config set` has no time yet: Python stamps one.
    let stamp = refusal.is_none()
        && matches!(get(&settings, "telemetry_consent"), Some(Canon::Str(a)) if a == "yes")
        && !get(&state, "telemetry_consent_time").is_some_and(truthy);
    let consent = telemetry_consent(refusal.is_some() || stamp, &settings, &state)?;
    let consent = role_consent(ctx, consent)?;
    let blocked = telemetry_blocked(refusal, consent)?;
    // `install_id()` writes a new random id unless one is saved.
    let saved = match get(&state, "install_id") {
        Some(Canon::Str(id))
            if id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            Some(id.clone())
        }
        None => None,
        Some(Canon::Str(id)) if printable(id) => None,
        _ => return None,
    };
    // `pending()`: `int(state.get("offset") or 0)` first, then nothing is
    // pending with no log or no yes time; otherwise it reads the log.
    match get(&state, "offset") {
        None | Some(Canon::Int(_) | Canon::Bool(_)) => {}
        Some(value) if !truthy(value) => {}
        Some(_) => return None,
    }
    let log = ctx.root.join("logs").join("events.jsonl");
    if std::fs::metadata(&log).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
        return None;
    }
    if stamp {
        make_dirs(&ctx.root, &["logs"])?;
        accept_consent(&store, &path)?;
        state = telemetry_state(&store, &path)?;
    }
    let since = match state_text(&state, "telemetry_consent_time", "")? {
        text if text.is_empty() => String::new(),
        text => format!(" since {text}"),
    };
    let last = state_text(&state, "last_send_day", "never")?;
    let fresh = match saved {
        Some(_) => None,
        None => Some(random_install_id()?),
    };
    // Python resolves the key in `enabled()` when nothing blocks, then again
    // for its source.
    let (has_key, source, misses) = if from_env {
        let (has_key, source) = telemetry_key()?;
        (has_key, source, 0)
    } else {
        let (has_key, missing) = telemetry_keychain_key()?;
        let lookups = if blocked.is_empty() { 2 } else { 1 };
        let source = if has_key { "keychain" } else { "none" };
        (has_key, source, if missing { lookups } else { 0 })
    };
    // Every check that can refuse is above the first write.
    // `events.log_path()` makes the `logs` folder.
    make_dirs(&ctx.root, &["logs"])?;
    let install = match (saved, fresh) {
        (Some(id), _) => id,
        (None, fresh) => {
            let id = fresh?;
            let mut next = state.clone();
            put(&mut next, "install_id", Canon::Str(id.clone()));
            store.write_json_if_changed(&path, &Canon::Map(next)).ok()?;
            id
        }
    };
    // Python counts after its first lookup, so that `secret.missing` row
    // is pending and the second one is not.
    let early = usize::from(misses == 2);
    for _ in 0..early {
        emit(ctx, "secret.missing", &[("source_kind", "keychain")]);
    }
    let pending = pending_events(&telemetry_state(&store, &path)?, &log, &install)?
        .0
        .len();
    for _ in early..misses {
        emit(ctx, "secret.missing", &[("source_kind", "keychain")]);
    }
    let (on, why) = if !blocked.is_empty() {
        (false, blocked)
    } else if !has_key {
        (false, TELEMETRY_NO_KEY.to_owned())
    } else {
        (true, "on".to_owned())
    };
    let out = format!(
        "telemetry: {} ({why})\nconsent: {consent}{since}  key: {source}\nendpoint: {endpoint}  install id: {install} (random)\npending: {pending} event(s); last send: {last}\nsee exactly what would be sent: careerbrew telemetry send --dry-run\n",
        if on { "on" } else { "off" }
    );
    said(out, 0)
}

/// Skip all bytes written before consent, including an incomplete row.
fn consent_offset(log: &Path) -> Option<usize> {
    match std::fs::metadata(log) {
        Ok(meta) => usize::try_from(meta.len()).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(0),
        Err(_) => None,
    }
}

/// What `telemetry.ask_on_start` does on this terminal.
pub(super) enum StartQuestion {
    /// Nothing to ask; `missing` when Python would log the absent key.
    Skip { missing: bool },
    /// Consent is unset and a key is here: ask after the start's writes.
    Ask,
    /// `config set` saved a yes with no time: `consent()` stamps it.
    Stamp,
}

/// The question's conditions, read before any write. None hands the start
/// to Python: settings or a role this cannot read for certain. After a saved
/// yes the binary sends by itself (`daily_send`).
pub(super) fn start_question(ctx: &Ctx) -> Option<Result<StartQuestion, String>> {
    let skip = StartQuestion::Skip { missing: false };
    if !telemetry_env_off()?.is_empty() {
        return Some(Ok(skip));
    }
    let vault = vault_context()?;
    let store = vault.store();
    let settings = stored_settings(&store)?;
    let saved = plain_map(&settings)?;
    if careerbrew_web::consent::says_no(saved) {
        return Some(Ok(skip));
    }
    match get(saved, "telemetry_consent") {
        Some(Canon::Str(answer)) if answer == "yes" => {
            let state = telemetry_state(&store, &ctx.root.join("telemetry.json"))?;
            if destination_refusal(ctx)?.is_some()
                || get(&state, "telemetry_consent_time").is_some_and(truthy)
            {
                return Some(Ok(skip));
            }
            consent_offset(&ctx.root.join("logs/events.jsonl"))?;
            return Some(Ok(StartQuestion::Stamp));
        }
        _ => {}
    }
    match posthog_refusal(ctx)? {
        None => {}
        Some(CORPORATE_POSTHOG_REFUSAL) => return Some(Ok(skip)),
        Some(_) => return None,
    }
    let (has_key, missing) = if std::env::var_os("CAREERBREW_POSTHOG_KEY").is_some() {
        (telemetry_key()?.0, false)
    } else {
        telemetry_keychain_key()?
    };
    if !has_key {
        return Some(Ok(StartQuestion::Skip { missing }));
    }
    // A yes writes these: each must be readable before the start begins.
    if let Err(message) = careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)? {
        return Some(Err(message));
    }
    editable_settings(&ctx.root, &store)?;
    telemetry_state(&store, &ctx.root.join("telemetry.json"))?;
    consent_offset(&ctx.root.join("logs/events.jsonl"))?;
    Some(Ok(StartQuestion::Ask))
}

const TELEMETRY_QUESTION: &str = "Share anonymous usage counts? [y/n] ";

/// The stamp `consent()` gives a yes on its first read: nothing from before
/// it is ever sent. It never fails the start.
pub(super) fn stamp_on_start(ctx: &Ctx) {
    let _ = stamp(ctx);
}

fn stamp(ctx: &Ctx) -> Option<()> {
    let vault = vault_context()?;
    make_dirs(&ctx.root, &["logs"])?;
    accept_consent(&vault.store(), &ctx.root.join("telemetry.json"))
}

/// `_ask_locked`: the question on stderr, at most once a day and three
/// times. It never fails the start, as in Python.
pub(super) fn ask_on_start(ctx: &Ctx) {
    let _ = ask_locked(ctx);
}

fn ask_locked(ctx: &Ctx) -> Option<()> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(ctx.root.join("telemetry-ask.lock"))
        .ok()?;
    // Another terminal is asking now.
    lock.try_lock().ok()?;
    let vault = vault_context()?;
    let store = vault.store();
    let settings = stored_settings(&store)?;
    let saved = plain_map(&settings)?;
    if careerbrew_web::consent::says_no(saved)
        || matches!(get(saved, "telemetry_consent"), Some(Canon::Str(answer)) if answer == "yes")
    {
        return None;
    }
    let path = ctx.root.join("telemetry.json");
    let mut state = telemetry_state(&store, &path)?;
    let today = crate::steps::rust18::py_now(ctx)?.date_naive().to_string();
    let asked = match get(&state, "ask_count") {
        Some(Canon::Int(n)) => n.to_string().parse::<u64>().ok()?,
        Some(other) if truthy(other) => return None,
        _ => 0,
    };
    if matches!(get(&state, "asked_day"), Some(Canon::Str(day)) if *day == today) || asked >= 3 {
        return None;
    }
    put(&mut state, "asked_day", Canon::Str(today));
    put(&mut state, "ask_count", Canon::Int((asked + 1).into()));
    store
        .write_json_if_changed(&path, &Canon::Map(state))
        .ok()?;
    eprint!(
        "\ncareerbrew: share anonymous usage counts?\n  What is sent: {TELEMETRY_WHAT}.\n  What is never sent: {TELEMETRY_NEVER}.\n  Where it goes: {TELEMETRY_WHERE}.\n  See the exact request first: careerbrew telemetry send --dry-run\n  Change it any time: careerbrew telemetry on | off (or DO_NOT_TRACK=1)\n"
    );
    for _ in 0..3 {
        eprint!("{TELEMETRY_QUESTION}");
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).ok()?;
        match line.trim().to_lowercase().as_str() {
            "y" | "yes" => return answer_yes(ctx, &store, &path),
            "n" | "no" => {
                save_consent(ctx, &store, "no")?;
                eprintln!(
                    "Telemetry is off. Nothing is sent. Change it any time: careerbrew telemetry on"
                );
                return Some(());
            }
            "" => break,
            _ => {}
        }
    }
    eprintln!("No answer. Nothing is sent. Answer later: careerbrew telemetry on | off");
    Some(())
}

fn save_consent(ctx: &Ctx, store: &Store, answer: &str) -> Option<()> {
    let value = Some(Canon::Str(answer.into()));
    let after = || emit(ctx, "config.set", &[("status", "ok")]);
    let open = answer == "yes";
    let saved = editable_settings(&ctx.root, store).and_then(|settings| {
        super::rust05::save_answer(&ctx.root, store, Some(&settings), value, open, after)
    });
    // The question fails no command, but a failed save names the file. A
    // settings file that cannot be read gives no `saved` at all.
    let text = match saved {
        Some(Ok(())) => return Some(()),
        Some(Err(failed)) => failed.text(),
        None => None,
    };
    let text = text.as_deref().unwrap_or(super::rust05::SETTING_RETRY);
    eprintln!("error: {text}");
    None
}

/// `set_consent("yes")`: the refusal of a destination, else the answer, the
/// consent clock and the saved install numbers.
fn answer_yes(ctx: &Ctx, store: &Store, path: &Path) -> Option<()> {
    if let Some(why) = destination_refusal(ctx)? {
        eprintln!("{why}");
        return Some(());
    }
    save_consent(ctx, store, "yes")?;
    let state = telemetry_state(store, path)?;
    if !get(&state, "install_sent").is_some_and(truthy)
        && matches!(get(&state, "install"), Some(Canon::Map(_)))
        && ctx.env.caps.events_on
    {
        emit_install(ctx, store, path, "personal")?;
    }
    eprintln!("Thank you. Telemetry is on. Change it any time: careerbrew telemetry off");
    Some(())
}

/// A saved yes with no time gets it at this read.
fn accept_consent(store: &Store, path: &Path) -> Option<()> {
    careerbrew_web::consent::start(store, path.parent()?)
}

/// Whether a yes saved now may start its time: PostHog is permitted here.
/// None hands an uncertain machine record to Python.
pub(super) fn consent_open(ctx: &Ctx) -> Option<bool> {
    Some(destination_refusal(ctx)?.is_none())
}

/// `telemetry._emit_install()`: the one install event, after a yes, then
/// the mark that stops a second one.
fn emit_install(ctx: &Ctx, store: &Store, path: &Path, tier: &str) -> Option<()> {
    let state = telemetry_state(store, path)?;
    let install = match get(&state, "install") {
        Some(Canon::Map(install)) if !get(&state, "install_sent").is_some_and(truthy) => install,
        _ => return Some(()),
    };
    let duration = match get(install, "duration_ms") {
        Some(value @ Canon::Int(_)) => value.clone(),
        _ => Canon::Int(0u64.into()),
    };
    let ok = matches!(get(install, "ok"), Some(Canon::Bool(true)));
    super::unowned::emit_fields(
        &ctx.root,
        "careerbrew.install",
        &[
            ("duration_ms", duration),
            ("ok", Canon::Bool(ok)),
            ("tier", Canon::Str(tier.to_owned())),
            ("story", Canon::Str("us-89".to_owned())),
        ],
    );
    let mut next = telemetry_state(store, path)?;
    put(&mut next, "install_sent", Canon::Bool(true));
    store.write_json_if_changed(path, &Canon::Map(next)).ok()?;
    Some(())
}

/// `telemetry record-install` with no off switch: save the numbers, and
/// emit them once when the saved answer is yes. None hands over before any
/// write.
pub(super) fn record_install(ctx: &Ctx, started: i64, ok: bool) -> Option<Outcome> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let duration = i64::try_from(now.as_millis()).ok()?.checked_sub(started);
    let Some(duration) = duration.filter(|ms| (0..=86_400_000).contains(ms)) else {
        return said(
            "error: --started must be a time in the last day, in epoch milliseconds\n".into(),
            2,
        );
    };
    let vault = vault_context()?;
    let store = vault.store();
    let path = ctx.root.join("telemetry.json");
    let mut state = telemetry_state(&store, &path)?;
    let saved = "install numbers saved locally (they leave only after a yes)\n";
    let kept = match get(&state, "install") {
        Some(Canon::Map(install)) => Some((
            !install.is_empty(),
            matches!(get(install, "ok"), Some(Canon::Bool(true))),
        )),
        None | Some(Canon::Null) => None,
        Some(_) => return None,
    };
    if get(&state, "install_sent").is_some_and(truthy) || kept.is_some_and(|(_, ok)| ok) {
        let line = if kept.is_some_and(|(any, _)| any) {
            saved
        } else {
            "install numbers not recorded (an off switch is set)\n"
        };
        return said(line.into(), 0);
    }
    let settings = stored_settings(&store)?;
    let yes = matches!(
        get(plain_map(&settings)?, "telemetry_consent"),
        Some(Canon::Str(answer)) if answer == "yes"
    );
    // `_role()`: a role this cannot read for certain goes to Python.
    let tier = match yes.then(|| posthog_refusal(ctx)) {
        None => "",
        Some(Some(None)) => "personal",
        Some(Some(Some(CORPORATE_POSTHOG_REFUSAL))) => "corporate",
        Some(_) => return None,
    };
    put(
        &mut state,
        "install",
        Canon::Map(vec![
            (
                Canon::Str("duration_ms".into()),
                Canon::Int((duration as u64).into()),
            ),
            (Canon::Str("ok".into()), Canon::Bool(ok)),
        ]),
    );
    store
        .write_json_if_changed(&path, &Canon::Map(state))
        .ok()?;
    if yes {
        emit_install(ctx, &store, &path, tier)?;
    }
    said(saved.into(), 0)
}

/// The default destinations are PostHog. Leave company endpoints and
/// ambiguous overrides to the Python transport, which checks each hop.
pub(super) fn posthog_destination(variable: &str) -> bool {
    let Some(url) = std::env::var_os(variable) else {
        return true;
    };
    url.to_str()
        .and_then(careerbrew_voice::models::hostname)
        .is_some_and(|host| {
            let host = host.trim_end_matches('.');
            host == "posthog.com" || host.ends_with(".posthog.com")
        })
}

pub(super) const CORPORATE_POSTHOG_REFUSAL: &str = "PostHog is disabled on corporate machines";

/// PyYAML reads the text, and its top mapping names `role` more than once.
fn repeated_role(text: &str) -> bool {
    careerbrew_vault::pyyaml_read::read(text).is_ok()
        && careerbrew_vault::json_yaml::top_key_count(text, "role") > 1
}

/// The outer None hands uncertain YAML to Python. Only an absent file
/// or an explicit personal role permits PostHog.
pub(super) fn posthog_refusal(ctx: &Ctx) -> Option<Option<&'static str>> {
    use careerbrew_vault::json_yaml::{strict_documents, yaml_error_line};
    const UNREADABLE: &str =
        "PostHog is disabled because machine.yaml is unreadable. Repair the file and retry.";
    const NO_ROLE: &str = "machine.yaml names no known role. Run `careerbrew machine set personal` or `careerbrew machine set corporate`.";
    let path = ctx.root.join("machine.yaml");
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Ok(meta) if meta.is_file() => {}
        _ => return Some(Some(UNREADABLE)),
    }
    let vault = vault_context()?;
    let Ok(Some(raw)) = vault.store().read_text(&path, None, false) else {
        return Some(Some(UNREADABLE));
    };
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    // PyYAML and yaml-rust2 disagree on which characters end a comment.
    if text.contains(['\r', '\u{85}', '\u{2028}', '\u{2029}', '\u{feff}']) {
        return None;
    }
    // The ordinary store reader keeps the last duplicate. Require a
    // single document with unique keys before trusting a personal role.
    let docs = match strict_documents(text) {
        Ok(docs) => docs,
        Err(_) if yaml_error_line(text).is_some() => return Some(Some(UNREADABLE)),
        // Two `role` keys never grant a role, in either order.
        Err(_) if repeated_role(text) => return Some(Some(NO_ROLE)),
        Err(_) => return None,
    };
    let fields = match docs.as_slice() {
        [Canon::Map(fields)] => fields,
        [] | [_] => return Some(Some(NO_ROLE)),
        _ => return None,
    };
    Some(match get(fields, "role") {
        Some(Canon::Str(role)) if role == "personal" => None,
        Some(Canon::Str(role)) if role == "corporate" => Some(CORPORATE_POSTHOG_REFUSAL),
        _ => Some(NO_ROLE),
    })
}

fn telemetry_on(ctx: &Ctx) -> Option<Outcome> {
    telemetry_or_refuse(ctx, turn_on)
}

fn turn_on(ctx: &Ctx) -> Option<Outcome> {
    let refusal = destination_refusal(ctx)?;
    if let Some(why) = refusal {
        return Some(Outcome {
            stdout: format!("error: {why}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        });
    }
    let vault = vault_context()?;
    let store = vault.store();
    if let Err(message) = careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let settings = editable_settings(&ctx.root, &store)?;
    let path = ctx.root.join("telemetry.json");
    let log = ctx.root.join("logs/events.jsonl");
    let state = telemetry_state(&store, &path)?;
    let accept = !matches!(get(&settings, "telemetry_consent"), Some(Canon::Str(answer)) if answer == "yes")
        || !get(&state, "telemetry_consent_time").is_some_and(truthy);
    if accept {
        consent_offset(&log)?;
    }
    let off = telemetry_env_off()?;
    let install_left = !get(&state, "install_sent").is_some_and(truthy)
        && matches!(get(&state, "install"), Some(Canon::Map(_)))
        && off.is_empty()
        && ctx.env.caps.events_on;
    if install_left
        && matches!(
            get(&state, "install"),
            Some(Canon::Map(install)) if matches!(get(install, "duration_ms"), Some(Canon::Bool(_)))
        )
    {
        return None;
    }
    let blocked = telemetry_blocked(refusal, "yes")?;
    let mut missing = false;
    let note = if !blocked.is_empty() {
        format!("note: nothing is sent while {blocked}\n")
    } else {
        let has_key = if std::env::var_os("CAREERBREW_POSTHOG_KEY").is_some() {
            telemetry_key()?.0
        } else {
            let (has_key, absent) = telemetry_keychain_key()?;
            missing = absent;
            has_key
        };
        if has_key {
            String::new()
        } else {
            format!("note: nothing is sent yet ({TELEMETRY_NO_KEY}); events are recorded locally until then\n")
        }
    };
    let yes = Some(Canon::Str("yes".into()));
    // The config.set event predates consent, so include it in the offset.
    let after = || emit(ctx, "config.set", &[("status", "ok")]);
    let saved = super::rust05::save_answer(&ctx.root, &store, Some(&settings), yes, true, after)?;
    if let Err(failed) = saved {
        return cli_error(ctx, "telemetry.on", "oserror", &failed.text()?);
    }
    if install_left && emit_install(ctx, &store, &path, "personal").is_none() {
        return cli_error(
            ctx,
            "telemetry.on",
            "oserror",
            "could not record the install event",
        );
    }
    if missing {
        emit(ctx, "secret.missing", &[("source_kind", "keychain")]);
    }
    said(
        format!(
            "telemetry on: careerbrew sends {TELEMETRY_WHAT}; never {TELEMETRY_NEVER}\nwhere: {TELEMETRY_WHERE}; see the exact request: careerbrew telemetry send --dry-run\n{note}"
        ),
        0,
    )
}

// ---------- indie review (wave 9) ----------

/// `YYYY-MM-DDTHH:MM[:SS]`, with `Z` or `+HH:MM` only after seconds: the
/// pinned clock forms Python and the domain crate read the same way.
/// Returns whether it carries an offset (copied from `rust25`).
fn pin_shape(pin: &str) -> Option<bool> {
    let b = pin.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    if b.len() < 16
        || !(digits(0..4)
            && b[4] == b'-'
            && digits(5..7)
            && b[7] == b'-'
            && digits(8..10)
            && b[10] == b'T'
            && digits(11..13)
            && b[13] == b':'
            && digits(14..16))
    {
        return None;
    }
    let seconds = b.len() >= 19 && b[16] == b':' && digits(17..19);
    let tail = &b[if seconds { 19 } else { 16 }..];
    match tail {
        [] => Some(false),
        _ if !seconds => None,
        [b'Z'] => Some(true),
        [sign, h1, h2, b':', m1, m2]
            if matches!(sign, b'+' | b'-')
                && [h1, h2, m1, m2].iter().all(|d| d.is_ascii_digit()) =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// A zone name Python's `ZoneInfo` and the domain crate both resolve to
/// the same zone (copied from `rust25`).
fn zone_ok(name: &str, resolved: &str) -> bool {
    let plain = !name.is_empty()
        && !name.starts_with('/')
        && name.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "_-+".contains(ch))
        });
    plain && resolved == name && Path::new("/usr/share/zoneinfo").join(name).is_file()
}

/// `calendar.now().date()` as (year, month, day), when a pinned clock or
/// the zone setting reads the same on both sides (copied from `rust25`'s
/// `clock_ok`). None refuses.
fn indie_today(store: &Store, root: &Path) -> Option<(i64, u32, u32)> {
    let zone_read = match careerbrew_vault::clock::read() {
        Err(std::env::VarError::NotPresent) => true,
        Ok(pin) => !pin_shape(&pin)?,
        Err(_) => return None,
    };
    if zone_read {
        let settings = yaml_or_null(store, &root.join("settings.yaml"))?;
        let configured = if !truthy(&settings) {
            None
        } else {
            match get(plain_map(&settings)?, "timezone") {
                None | Some(Canon::Null) => None,
                Some(Canon::Str(name)) if name.is_empty() => None,
                Some(Canon::Str(name)) => Some(name.clone()),
                Some(_) => return None,
            }
        };
        match configured {
            Some(name) => {
                if !zone_ok(&name, careerbrew_tutor::local_zone(root).name()) {
                    return None;
                }
            }
            None => {
                let tz = std::env::var("TZ").unwrap_or_default();
                let name = tz.trim_start_matches(':');
                if !name.is_empty() && !zone_ok(name, careerbrew_tutor::system_zone().name()) {
                    return None;
                }
            }
        }
    }
    let day = careerbrew_teacher::today(root).to_string();
    let b = day.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    Some((
        day[..4].parse().ok()?,
        day[5..7].parse().ok()?,
        day[8..10].parse().ok()?,
    ))
}

/// `store.read_jsonl`, refused on a line break or space Python's
/// `splitlines`/`strip` read differently (copied from `rust25`).
fn jsonl_rows(store: &Store, path: &Path) -> Option<Vec<Canon>> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let text = store.read_text(path, None, false).ok()?.unwrap_or_default();
    if text.chars().any(|ch| {
        matches!(
            ch,
            '\r' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1f}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }) {
        return None;
    }
    text.split('\n')
        .filter(|line| !line.trim().is_empty())
        .map(|line| careerbrew_vault::json_yaml::json_read(line).ok())
        .collect()
}

/// A Python `float()` of a stored number that converts exactly the same
/// way (copied from `rust25`).
fn indie_number(value: &Canon) -> Option<f64> {
    match value {
        Canon::Float(value) if value.is_finite() => Some(*value),
        Canon::Int(value) => {
            let n: i64 = value.to_string().parse().ok()?;
            (n.unsigned_abs() <= 1 << 53).then_some(n as f64)
        }
        _ => None,
    }
}

/// `round(value, 1)`, or None at an exact tie (copied from `rust25`).
fn indie_round1(value: f64) -> Option<f64> {
    let quarter = value * 4.0;
    if quarter.fract() == 0.0 && quarter.abs() < 9.0e15 && (quarter as i64) % 2 != 0 {
        return None;
    }
    let out = careerbrew_reports::py_round(value, 1);
    out.is_finite().then_some(out)
}

fn opt_float(value: Option<f64>) -> String {
    value.map_or("null".to_owned(), careerbrew_reports::py_repr)
}

/// `json.dumps(indie.progress(at))` for this year and month (copied from
/// `rust25`'s `progress`).
fn indie_progress_json(store: &Store, root: &Path, year: i64, month: u32) -> Option<String> {
    let goal = yaml_or_null(store, &root.join("indie").join("goal.yaml"))?;
    let goal = if truthy(&goal) {
        plain_map(&goal)?.clone()
    } else {
        Vec::new()
    };
    let target = match get(&goal, "monthly") {
        None => 0.0,
        Some(Canon::Bool(_)) => return None,
        Some(value) if !truthy(value) => 0.0,
        Some(value) => indie_number(value)?,
    };
    let by = match get(&goal, "by") {
        None => quoted(""),
        Some(Canon::Null) => "null".to_owned(),
        Some(Canon::Str(by)) => quoted(by),
        Some(_) => return None,
    };
    let back = |(y, m): (i64, u32)| if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let last = back((year, month));
    let prev = back(last);
    if !(1..=9999).contains(&prev.0) {
        return None;
    }
    let label = |(y, m): (i64, u32)| format!("{y:04}-{m:02}");
    let mut by_month: Vec<(String, f64)> = Vec::new();
    for row in jsonl_rows(store, &root.join("indie").join("income.jsonl"))? {
        let row = plain_map(&row)?;
        let Some(Canon::Str(month)) = get(row, "month") else {
            return None;
        };
        let amount = indie_number(get(row, "amount")?)?;
        match by_month.iter_mut().find(|(m, _)| m == month) {
            Some((_, sum)) => *sum += amount,
            None => by_month.push((month.clone(), 0.0 + amount)),
        }
    }
    let pct = |month: &str| -> Option<Option<f64>> {
        if target == 0.0 {
            return Some(None);
        }
        match by_month.iter().find(|(m, _)| m == month) {
            None => Some(None),
            Some((_, sum)) => indie_round1(100.0 * sum / target).map(Some),
        }
    };
    Some(format!(
        "{{\"set\": {}, \"by\": {by}, \"month\": {}, \"percent\": {}, \"previous_percent\": {}, \"months_recorded\": {}}}",
        target != 0.0,
        quoted(&label(last)),
        opt_float(pct(&label(last))?),
        opt_float(pct(&label(prev))?),
        by_month.len()
    ))
}

/// One bet `indie review` counts: not killed, and its folder is there.
struct ReviewBet {
    id: String,
    state: String,
    kind: String,
    path: String,
    decided: usize,
    first_reading: String,
}

/// The active bets of `indie.bets()`, in file order. None refuses a shape
/// Python would raise on or print differently.
fn review_bets(store: &Store, root: &Path) -> Option<Vec<ReviewBet>> {
    let data = yaml_or_null(store, &root.join("indie").join("bets.yaml"))?;
    if !truthy(&data) {
        return Some(Vec::new());
    }
    let Some(all) = get(plain_map(&data)?, "bets") else {
        return Some(Vec::new());
    };
    let mut active = Vec::new();
    for (id, bet) in plain_map(all)? {
        let Canon::Str(id) = id else { return None };
        let bet = plain_map(bet)?;
        let Canon::Str(state) = get(bet, "state")? else {
            return None;
        };
        if state == "killed" {
            continue;
        }
        let Canon::Str(path) = get(bet, "path")? else {
            return None;
        };
        // `Path("")` is the working folder, and `git -C ""` stays in it.
        let folder = if path.is_empty() { "." } else { path.as_str() };
        match std::fs::metadata(folder) {
            _ if path.contains('\0') => continue,
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                continue
            }
            Err(_) => return None,
        }
        let kind = match get(bet, "kind") {
            None => String::new(),
            Some(Canon::Str(kind)) => kind.clone(),
            Some(_) => return None,
        };
        let decided = match get(bet, "decided_readings") {
            None => 0,
            Some(value) if !truthy(value) => 0,
            Some(Canon::Int(n)) => n.to_string().parse().ok()?,
            Some(_) => return None,
        };
        active.push(ReviewBet {
            id: id.clone(),
            state: state.clone(),
            kind,
            path: path.clone(),
            decided,
            first_reading: match get(bet, "first_reading") {
                Some(Canon::Str(first)) => first.clone(),
                _ => String::new(),
            },
        });
    }
    Some(active)
}

/// `date.fromisoformat` of the two forms a person types.
fn review_day(text: &str) -> Option<chrono::NaiveDate> {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let parts = match text.len() {
        8 if digits(text) => (&text[..4], &text[4..6], &text[6..]),
        10 if text.is_ascii() && &text[4..5] == "-" && &text[7..8] == "-" => {
            (&text[..4], &text[5..7], &text[8..])
        }
        _ => return None,
    };
    if !(digits(parts.0) && digits(parts.1) && digits(parts.2)) {
        return None;
    }
    let year: i32 = parts.0.parse().ok()?;
    if year == 0 {
        return None;
    }
    chrono::NaiveDate::from_ymd_opt(year, parts.1.parse().ok()?, parts.2.parse().ok()?)
}

/// One day row of an active bet.
struct Logged {
    day: chrono::NaiveDate,
    hours: f64,
    asks: i64,
}

/// The day rows of the active bets. Python reads the day, the hours and the
/// asks of these rows only.
fn review_logged(store: &Store, root: &Path, active: &[ReviewBet]) -> Option<Vec<Logged>> {
    let mut logged = Vec::new();
    for row in jsonl_rows(store, &root.join("indie").join("days.jsonl"))? {
        let row = plain_map(&row)?;
        let bet = match get(row, "bet")? {
            Canon::List(_) | Canon::Map(_) => return None,
            Canon::Str(bet) => bet,
            _ => continue,
        };
        if !active.iter().any(|b| &b.id == bet) {
            continue;
        }
        let Canon::Str(day) = get(row, "day")? else {
            return None;
        };
        let Some(Canon::Float(hours)) = get(row, "hours") else {
            return None;
        };
        let asks = match get(row, "asks") {
            None => 0,
            Some(Canon::Int(n)) => n.to_string().parse::<i32>().ok()?.into(),
            Some(_) => return None,
        };
        logged.push(Logged {
            day: review_day(day)?,
            hours: hours.is_finite().then_some(*hours)?,
            asks,
        });
    }
    Some(logged)
}

/// `indie._adapter_hours`: Some(None) where Python reads no data, None
/// where it would raise or the answer is of another shape.
fn adapter_hours(command: &str, ident: &str, days: i64) -> Option<Option<f64>> {
    use std::process::{Command, Stdio};
    if days <= 0 {
        return Some(Some(0.0));
    }
    let Ok(words) = careerbrew_voice::shlex::split(command) else {
        return Some(None);
    };
    let argv: Vec<String> = words
        .iter()
        .map(|word| {
            word.replace("{project}", ident)
                .replace("{days}", &days.to_string())
        })
        .collect();
    let (program, rest) = argv.split_first()?;
    let spawned = Command::new(program)
        .args(rest)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = spawned else {
        return Some(None);
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let Ok(Some(done)) = careerbrew_vault::capture::read_within(&mut child, deadline) else {
        return Some(None);
    };
    if !done.status.success() {
        return Some(None);
    }
    let out = done.stdout;
    let Ok(text) = String::from_utf8(out) else {
        return Some(None);
    };
    let Ok(answer) = careerbrew_vault::json_yaml::json_read(&text) else {
        return Some(None);
    };
    let Canon::Map(pairs) = &answer else {
        return Some(None);
    };
    let ms = match pairs
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == "toolMs"))
    {
        None => return Some(None),
        Some((_, Canon::Null | Canon::List(_) | Canon::Map(_))) => return Some(None),
        Some((_, value)) => indie_number(value)?,
    };
    Some(Some(ms / 3_600_000.0))
}

/// One week of the review.
struct Week {
    ending: String,
    outcomes: usize,
    hours: Option<f64>,
    asks: i64,
    per_hour: Option<f64>,
    per_ask: Option<f64>,
    has_rows: bool,
}

/// One bet row of the review.
struct BetRow {
    id: String,
    state: String,
    kind: String,
    outcomes: usize,
    status: String,
    held: bool,
}

/// `indie._ratio`.
fn ratio(a: Option<f64>, b: usize) -> Option<f64> {
    a.filter(|_| b > 0)
        .map(|a| careerbrew_reports::py_round(a / b as f64, 2))
}

/// The bet rows, sorted by id: `indie.readings()` and `indie.held`.
fn review_rows(
    store: &Store,
    root: &Path,
    active: &[ReviewBet],
    outcomes: &[usize],
) -> Option<Vec<BetRow>> {
    let readings = jsonl_rows(store, &root.join("indie").join("measures.jsonl"))?;
    let bet_of = |row: &Canon| match row {
        Canon::Map(pairs) => get(pairs, "bet").cloned(),
        _ => None,
    };
    if !readings.iter().all(|row| bet_of(row).is_some()) {
        return None;
    }
    let mut rows = Vec::new();
    for (bet, &outcomes) in active.iter().zip(outcomes) {
        let mine: Vec<&Pairs> = readings
            .iter()
            .filter(|row| matches!(bet_of(row), Some(Canon::Str(id)) if id == bet.id))
            .map(plain_map)
            .collect::<Option<_>>()?;
        let kept = |skip: usize| {
            mine.iter()
                .skip(skip)
                .filter(|row| !get(row, "removed").is_some_and(truthy))
                .collect::<Vec<_>>()
        };
        let status = |row: &Pairs| match get(row, "status") {
            Some(Canon::Str(status)) => Some(status.clone()),
            _ => None,
        };
        let held = careerbrew_reports::review::indie_held_since(
            &bet.id,
            bet.decided,
            &bet.first_reading,
            &readings,
        );
        rows.push(BetRow {
            id: bet.id.clone(),
            state: bet.state.clone(),
            kind: bet.kind.clone(),
            outcomes,
            status: match kept(0).last() {
                Some(row) => status(row)?,
                None => "no-data".to_owned(),
            },
            held,
        });
    }
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    Some(rows)
}

/// `indie review`: per week the outcomes on each active bet's default
/// branch, the agent-hours and the owner asks; then the bets and the trend.
/// The text form ends with a run page.
fn indie_review(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Python's `machine.guard("indie")` answers before the weeks are checked.
    if ctx.root.is_absolute() && super::rust19::corporate(ctx) == Some(true) {
        return super::rust19::role_error(ctx, "indie.review");
    }
    let json = args.flag("json");
    let weeks: i64 = match args.get("weeks") {
        Value::Missing => 4,
        Value::Text(text) | Value::Number(text) => text.parse().ok()?,
        Value::Int(n) => *n,
        _ => return None,
    };
    if !(1..=26).contains(&weeks) {
        return None;
    }
    let vault = vault_context()?;
    let store = vault.store();
    personal_role(&store, &ctx.root)?;
    let (year, month, _) = indie_today(&store, &ctx.root)?;
    let active = review_bets(&store, &ctx.root)?;
    let logged = review_logged(&store, &ctx.root, &active)?;
    let settings = stored_settings(&store)?;
    let adapter = match get(plain_map(&settings)?, "indie_agent_time_command") {
        Some(value) if truthy(value) => match value {
            Canon::Str(command) => Some(command.clone()),
            _ => return None,
        },
        _ => None,
    };
    let goal = indie_progress_json(&store, &ctx.root, year, month)?;

    // A week includes its ending day and the six previous local dates.
    let zone = careerbrew_feed::local_zone();
    let today = careerbrew_feed::now().with_timezone(&zone).date_naive();
    let back = |days: i64| today - chrono::Duration::days(days);
    let since = careerbrew_memory::memory_sync::local_naive(
        zone,
        back(7 * weeks - 1).and_hms_opt(0, 0, 0)?,
    )?;
    let times = active
        .iter()
        .map(|bet| super::rust28b2_indie::outcome_times(&bet.path, &since))
        .collect::<Option<Vec<_>>>()?;
    let cumulative = match &adapter {
        Some(command) => active
            .iter()
            .map(|bet| {
                (0..=weeks)
                    .map(|k| adapter_hours(command, &bet.id, 7 * k))
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };

    let round = |x: f64| careerbrew_reports::py_round(x, 2);
    let mut out_weeks = Vec::new();
    for k in (0..weeks).rev() {
        let (start, end) = (back(7 * (k + 1)), back(7 * k));
        let in_week = |day: chrono::NaiveDate| start < day && day <= end;
        let outcomes = times
            .iter()
            .flatten()
            .filter(|t| in_week(t.with_timezone(&zone).date_naive()))
            .count();
        let mine: Vec<&Logged> = logged.iter().filter(|r| in_week(r.day)).collect();
        let has_rows = !mine.is_empty();
        let hours = if adapter.is_some() {
            let k = usize::try_from(k).ok()?;
            let parts: Option<Vec<f64>> = cumulative
                .iter()
                .map(|cum| Some(cum[k + 1]? - cum[k]?))
                .collect();
            parts
                .filter(|parts| !parts.is_empty())
                .map(|parts| round(careerbrew_exercises::py::fsum(parts).max(0.0)))
        } else {
            has_rows.then(|| round(careerbrew_exercises::py::fsum(mine.iter().map(|r| r.hours))))
        };
        let asks: i64 = mine.iter().map(|r| r.asks).sum();
        out_weeks.push(Week {
            ending: end.to_string(),
            outcomes,
            hours,
            asks,
            per_hour: ratio(hours, outcomes),
            per_ask: if has_rows {
                ratio(Some(asks as f64), outcomes)
            } else {
                None
            },
            has_rows,
        });
    }
    let counts: Vec<usize> = times.iter().map(Vec::len).collect();
    let bets = review_rows(&store, &ctx.root, &active, &counts)?;

    let half = usize::try_from((weeks / 2).max(1)).ok()?;
    let old = &out_weeks[..half];
    let new = &out_weeks[out_weeks.len() - half..];
    let mean = |rows: &[Week]| {
        let total: usize = rows.iter().map(|w| w.outcomes).sum();
        Some(round(total as f64 / rows.len() as f64))
    };
    let hours_cost = |rows: &[Week]| {
        let have: Vec<&Week> = rows.iter().filter(|w| w.hours.is_some()).collect();
        let total = careerbrew_exercises::py::fsum(have.iter().filter_map(|w| w.hours));
        ratio(Some(total), have.iter().map(|w| w.outcomes).sum())
    };
    let asks_cost = |rows: &[Week]| {
        let have: Vec<&Week> = rows.iter().filter(|w| w.has_rows).collect();
        let total: i64 = have.iter().map(|w| w.asks).sum();
        ratio(Some(total as f64), have.iter().map(|w| w.outcomes).sum())
    };
    let trend = [
        ("outcomes", mean(old), mean(new)),
        ("hours_per_outcome", hours_cost(old), hours_cost(new)),
        ("asks_per_outcome", asks_cost(old), asks_cost(new)),
    ];
    let total: usize = out_weeks.iter().map(|w| w.outcomes).sum();

    // Everything the run page depends on is read before the first write.
    let page = if json {
        None
    } else {
        Some((super::run_page::open(ctx)?, ctx.say_terms()?))
    };
    make_dirs(&ctx.root, &["indie"])?;
    emit_json(
        ctx,
        "indie.review",
        &[
            ("weeks", weeks.to_string()),
            ("outcomes", total.to_string()),
            ("bets", bets.len().to_string()),
        ],
    );
    if let Some((pages, terms)) = page {
        return indie_review_text(
            ctx,
            pages,
            &out_weeks,
            &bets,
            (trend[1].1, trend[1].2),
            &terms,
        );
    }
    let week_rows: Vec<String> = out_weeks
        .iter()
        .map(|w| {
            format!(
                "{{\"week_ending\": {}, \"outcomes\": {}, \"agent_hours\": {}, \"asks\": {}, \"hours_per_outcome\": {}, \"asks_per_outcome\": {}}}",
                quoted(&w.ending),
                w.outcomes,
                opt_float(w.hours),
                w.asks,
                opt_float(w.per_hour),
                opt_float(w.per_ask)
            )
        })
        .collect();
    let bet_rows: Vec<String> = bets
        .iter()
        .map(|b| {
            format!(
                "{{\"bet\": {}, \"state\": {}, \"kind\": {}, \"outcomes\": {}, \"metric_status\": {}, \"held\": {}}}",
                quoted(&b.id),
                quoted(&b.state),
                quoted(&b.kind),
                b.outcomes,
                quoted(&b.status),
                b.held
            )
        })
        .collect();
    let trend: Vec<String> = trend
        .iter()
        .map(|(name, earlier, recent)| {
            format!(
                "\"{name}\": {{\"earlier\": {}, \"recent\": {}}}",
                opt_float(*earlier),
                opt_float(*recent)
            )
        })
        .collect();
    let source = if adapter.is_some() {
        "adapter"
    } else {
        "sessions"
    };
    said(
        format!(
            "{{\"weeks\": [{}], \"bets\": [{}], \"trend\": {{{}}}, \"goal\": {goal}, \"hours_source\": \"{source}\"}}\n",
            week_rows.join(", "),
            bet_rows.join(", "),
            trend.join(", ")
        ),
        0,
    )
}

/// The text form: `runs.indie_review`, or the step lines with `run_pages`
/// off.
fn indie_review_text(
    ctx: &Ctx,
    pages: super::run_page::Pages,
    weeks: &[Week],
    bets: &[BetRow],
    (earlier, recent): (Option<f64>, Option<f64>),
    terms: &[String],
) -> Option<Outcome> {
    use super::run_page::{Count, Item, Run};
    let n = weeks.len();
    let total: usize = weeks.iter().map(|w| w.outcomes).sum();
    let or_none =
        |value: Option<f64>| value.map_or("no-data".to_owned(), careerbrew_reports::py_repr);
    let count = |name: &'static str, value: usize| Count {
        name,
        shown: value.to_string(),
        json: value.to_string(),
    };
    let headline = format!(
        "indie review: {total} outcome(s) in {n} week(s); agent-hours per outcome {} -> {}",
        or_none(earlier),
        or_none(recent)
    );
    let mut next: Vec<Item> = bets
        .iter()
        .filter(|b| !b.held && b.status == "no-data" && b.state == "active")
        .map(|b| Item {
            label: format!("Measure {}", b.id),
            id: format!("measure-{}", b.id),
            command: format!("careerbrew indie measure {}", b.id),
            ..Default::default()
        })
        .collect();
    // `runs.MAX_NEXT`.
    next.truncate(12);
    let run = Run {
        run: "indie-review",
        title: "Indie review",
        done: weeks
            .iter()
            .map(|w| Item {
                label: format!("Week to {}: {} outcome(s)", w.ending, w.outcomes),
                id: format!("week-{}", w.ending),
                evidence: format!(
                    "{}; {} ask(s)",
                    w.per_hour
                        .map_or("no agent-hours recorded".to_owned(), |v| {
                            format!(
                                "{} agent-hour(s) per outcome",
                                careerbrew_reports::py_repr(v)
                            )
                        }),
                    w.asks
                ),
                ..Default::default()
            })
            .collect(),
        blockers: bets
            .iter()
            .filter(|b| b.held)
            .map(|b| Item {
                label: format!("{} is held", b.id),
                id: format!("held-{}", b.id),
                why: "its metric was under the pivot line twice in a row".into(),
                command: format!(
                    "careerbrew indie decide {} persevere|pivot|kill --yes",
                    b.id
                ),
                ..Default::default()
            })
            .collect(),
        next,
        counts: vec![
            count("weeks", n),
            count("outcomes", total),
            count("bets", bets.len()),
        ],
        commands: &["careerbrew indie review"],
        tables: Vec::new(),
        page_headline: headline.clone(),
        headline,
    };
    let mut stdout = String::new();
    if !pages.on() {
        for w in weeks {
            stdout.push_str(&super::say_text(
                &format!(
                    "  week to {}: {} outcome(s), {} agent-hour(s), {} h per outcome, {} ask(s)",
                    w.ending,
                    w.outcomes,
                    or_none(w.hours),
                    or_none(w.per_hour),
                    w.asks
                ),
                terms,
            ));
        }
        stdout.push_str(&super::say_text(
            &format!("indie review: {total} outcome(s) in {n} week(s)"),
            terms,
        ));
    }
    let done = pages.finish(&run, terms)?;
    stdout.push_str(&done.stdout);
    if let Some(e) = done.event {
        emit_json(
            ctx,
            "report.write",
            &[
                ("command", quoted(e.command)),
                ("status", quoted(e.status)),
                ("done", e.done.to_string()),
                ("blockers", e.blockers.to_string()),
                ("next", e.next.to_string()),
            ],
        );
    }
    said(stdout, 0)
}

#[cfg(test)]
mod competing_writer {
    use super::*;
    use std::{cell::Cell, env, fs, process::Command};

    thread_local! {
        static REPLACE: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    pub(super) fn before_lock(path: &Path) {
        if let Some(text) = REPLACE.take() {
            let next = path.with_extension("next");
            fs::write(&next, text).unwrap();
            fs::rename(next, path).unwrap();
        }
    }

    /// Runs the command while another writer saves `changed`, and returns
    /// what it said and the records it left.
    fn check(command: &str, tail: &[&str], changed: &'static str) -> Option<(Outcome, String)> {
        // Isolate the vault paths from the rest of the test binary.
        if env::var_os("CB_PROJECT_WRITER_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env_clear()
                .env("HOME", home.path())
                .env("CB_PROJECT_WRITER_TEST", "1")
                .env("CAREERBREW_HOME", home.path().join("records"))
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return None;
        }
        let root = PathBuf::from(env::var_os("CAREERBREW_HOME").unwrap());
        fs::create_dir_all(root.join("work")).unwrap();
        fs::write(root.join(".plaintext"), "").unwrap();
        let path = root.join("work/projects.yaml");
        fs::write(&path, "projects: {alpha: {}, beta: {}}\n").unwrap();
        let ctx = Ctx {
            root,
            env: &crate::Env {
                columns: None,
                stdout_is_terminal: false,
                caps: crate::events::Caps::from_env(|_| None),
            },
            reg: &crate::registry::Registry::load().unwrap(),
            reason: Default::default(),
        };
        let args: Vec<_> = tail.iter().map(|s| (*s).to_owned()).collect();
        let parsed = crate::args::parse(ctx.reg, command, &args).unwrap();
        REPLACE.set(Some(changed));
        let said = serve(command, &parsed, &ctx, &[]).expect("an answer");
        assert!(REPLACE.take().is_none(), "did not reach the lock");
        Some((said, fs::read_to_string(path).unwrap()))
    }

    #[test]
    fn removal_preserves_a_new_reference() {
        let changed = "projects: {alpha: {}, beta: {links: [alpha]}}\n";
        if let Some((said, left)) = check("work.project.remove", &["alpha", "--yes"], changed) {
            assert_ne!(said.code, 0, "{}", said.stdout);
            assert!(said.stdout.contains("beta name alpha"), "{}", said.stdout);
            assert_eq!(left, changed);
        }
    }

    #[test]
    fn changing_rules_preserves_another_project_edit() {
        if let Some((said, left)) = check(
            "work.project.rules-set",
            &["alpha", "--text", "Updated", "--yes"],
            "projects: {alpha: {}, beta: {standing_rules: Concurrent}}\n",
        ) {
            assert_eq!(said.code, 0, "{}", said.stdout);
            assert!(left.contains("Updated"), "{left}");
            assert!(left.contains("Concurrent"), "{left}");
        }
    }
}
