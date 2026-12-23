//! Native CLI handlers owned by `rust-05` (see `steps/mod.rs`): the storage
//! port's settings and approval-receipt commands.
//!
//! - `config show`: `config.effective` through the rust-02 settings rows.
//! - `config set <key> <value>`: `config.set_value` (the rust-02
//!   validators) under the settings lock, and its `KeyError` and
//!   `ValueError` lines.
//! - `config unset <key>`: `config.unset` under the settings lock.
//! - `approvals list|guidance|show`: readers over `Receipts` (no lock).
//! - `approvals decide`: `Receipts::decide` under the receipt lock.
//!
//! Every line is redacted as Python's `say` does (`super::said`).
//!
//! Refusals (exit 64, Python runs the command), always before any write:
//! a redaction source that could read differently from Python
//! (`Ctx::say_terms`), a data root or key path the vault context cannot
//! resolve the way Python does, read errors, a non-string printed value
//! or settings outside the shared YAML reader. Only `approvals show`
//! reports queue validation errors directly.
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::{events, Outcome};
use careerbrew_policy::approvals;
use careerbrew_policy::vectors::Out;
use careerbrew_policy::Rules;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::receipts::{ReceiptError, Receipts, Runtime};
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use std::io::Write;
use std::path::Path;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust05.rs`.
pub const COMMANDS: &[&str] = &[
    "config.show",
    "config.set",
    "config.unset",
    "telemetry.off",
    "approvals.list",
    "approvals.guidance",
    "approvals.show",
    "approvals.decide",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-05",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Every command prints through `say`. The terms are read first: a
    // source that could read differently refuses before any write.
    let terms = ctx.say_terms()?;
    let vault = vault_context()?;
    let store = vault.store();
    // How the command's `say` calls split its text (`super::said`). A list
    // has one call per record and a record's text may hold a line break, so
    // those two use the guarded form; they write no record before it.
    let (out, how) = match name {
        // Redacted inside, before its event row.
        "config.show" => return config_show(ctx, &store, &terms),
        "config.set" => (config_set(args, ctx, &store)?, Said::One),
        "config.unset" => (config_unset(args, ctx, &store)?, Said::One),
        "telemetry.off" => (telemetry_off(ctx, &store)?, Said::One),
        "approvals.list" => (approvals_list(&store)?, Said::Unknown),
        "approvals.guidance" => (approvals_guidance(&store)?, Said::Unknown),
        "approvals.show" => (approvals_show(args, ctx, &store)?, Said::One),
        "approvals.decide" => (approvals_decide(args, ctx, &store)?, Said::One),
        _ => return None,
    };
    super::said(out, &terms, how)
}

fn ok(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// The vault context from the environment, when it resolves the key path
/// as Python's `keyfile.key_path` does (`Path.home()` and `expanduser`).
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

// ---------- event rows ----------

/// Appends one row to `<data root>/logs/events.jsonl`, as `events.write_row`.
fn append_row(ctx: &Ctx, row: &str) {
    if !ctx.env.caps.events_on {
        return;
    }
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(row.as_bytes());
    }
}

fn now_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    events::stamp(secs)
}

/// One sorted row of fixed id fields plus `ts` and `v`, as `events.emit`
/// writes it. `fields` are in sorted key order and all sort before `ts`.
fn row(fields: &[(&str, &str)], tail: &[(&str, &str)]) -> String {
    let mut out = String::from("{");
    let ts = now_stamp();
    let all = fields
        .iter()
        .copied()
        .chain([("ts", ts.as_str()), ("v", events::version())])
        .chain(tail.iter().copied());
    for (i, (key, value)) in all.enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        crate::render::py_string(key, &mut out);
        out.push_str(": ");
        crate::render::py_string(value, &mut out);
    }
    out.push_str("}\n");
    out
}

// ---------- config unset ----------

/// Read a settings mapping without creating a missing key. Python drops
/// comments and rewrites scalar styles when it saves the new mapping.
pub(super) fn editable_settings(
    root: &std::path::Path,
    store: &Store,
) -> Option<Vec<(Canon, Canon)>> {
    let path = root.join("settings.yaml");
    let raw = store.read_text(&path, Some(""), false).ok()??;
    let value = careerbrew_vault::json_yaml::settings_for_edit(&raw).ok()?;
    let items = match value {
        Canon::Map(items) => items,
        Canon::Null | Canon::Bool(false) => Vec::new(),
        Canon::List(v) if v.is_empty() => Vec::new(),
        Canon::Str(v) if v.is_empty() => Vec::new(),
        Canon::Int(n) if n == 0.into() => Vec::new(),
        _ => return None,
    };
    Some(items)
}

/// Validate before taking the lock, then check the snapshot under the
/// same lock Python takes. Do not overwrite a concurrent settings edit.
pub(super) fn edit_setting(
    root: &std::path::Path,
    store: &Store,
    before: &[(Canon, Canon)],
    key: &str,
    change: Option<Canon>,
) -> Option<()> {
    let mut items = before.to_vec();
    let pos = items
        .iter()
        .position(|(k, _)| matches!(k, Canon::Str(name) if name==key));
    let write = match (pos, change) {
        (Some(i), Some(value)) => {
            items[i].1 = value;
            true
        }
        (None, Some(value)) => {
            items.push((Canon::Str(key.into()), value));
            true
        }
        (Some(i), None) => items.remove(i).1 != Canon::Null,
        (None, None) => false,
    };
    let text = if write {
        Some(crate::pyyaml::safe_dump(&Canon::Map(items))?)
    } else {
        None
    };
    let path = root.join("settings.yaml");
    careerbrew_vault::lock::with_lock(&path, || {
        if editable_settings(root, store)? != before {
            return None;
        }
        if let Some(text) = text {
            store.write_text(&path, &text).ok()?;
        }
        Some(())
    })
    .ok()?
}

fn config_unset(args: &Parsed, ctx: &Ctx, store: &Store) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let key = args.text("key")?;
    let before = editable_settings(&ctx.root, store)?;
    edit_setting(&ctx.root, store, &before, key, None)?;
    // `cli.main` names this run `config` (the subparser's dest is `action`,
    // not `sub`), so the row is written here, not by `main`.
    let ms = started.elapsed().as_millis() as u64;
    events::emit_command(&ctx.env.caps, "config", true, ms);
    Some(Outcome {
        stdout: format!("{key} back to its default\n"),
        stderr: String::new(),
        code: 0,
        emit_event: false,
    })
}

// ---------- config show and set (the rust-02 settings rows) ----------

/// One answer of the rust-02 `settings` vector set (`careerbrew_purevec`)
/// for `op` over the stored settings, in the typed `{t, v}` form. `extra`
/// holds more input fields, already JSON text (`"key": ..., "raw": ...`).
fn settings_op(op: &str, settings: &Canon, extra: &str) -> Option<Canon> {
    let mut text = String::from("{\"vectors\": [{\"id\": \"native\", \"op\": ");
    crate::render::py_string(op, &mut text);
    text.push_str(", \"input\": {\"settings\": ");
    text.push_str(&settings.to_json().to_string());
    text.push_str(extra);
    text.push_str("}}]}");
    let fixture = text.parse().ok()?;
    let answer = careerbrew_purevec::run("settings", &fixture).ok()?;
    let output = &answer["results"][0]["output"]["ok"];
    // The answer is plain JSON, not the typed form: wrap it as a typed
    // value through its JSON text, a map of `{t, v}` leaves.
    plain_to_canon(&output.to_string())
}

/// Reads the JSON text of a plain answer (objects whose leaves are typed
/// `{t, v}` values) as a typed map, so callers use one value type.
fn plain_to_canon(json: &str) -> Option<Canon> {
    let parsed = crate::registry::parse(json).ok()?;
    from_answer(&parsed)
}

fn from_answer(value: &crate::registry::Json) -> Option<Canon> {
    use crate::registry::Json;
    // A typed leaf: an object with a string `t`.
    if let Some(Json::Str(kind)) = value.get("t") {
        let text = value.get("v");
        return Some(match (kind.as_str(), text) {
            ("null", _) => Canon::Null,
            ("bool", Some(Json::Bool(b))) => Canon::Bool(*b),
            ("int", Some(Json::Str(n))) => Canon::Int(n.parse().ok()?),
            ("str", Some(Json::Str(s))) => Canon::Str(s.clone()),
            ("float", Some(Json::Str(bits))) => {
                Canon::Float(f64::from_bits(u64::from_str_radix(bits, 16).ok()?))
            }
            ("list", Some(Json::Array(items))) => {
                Canon::List(items.iter().map(from_answer).collect::<Option<_>>()?)
            }
            ("map", Some(Json::Array(pairs))) => Canon::Map(
                pairs
                    .iter()
                    .map(|pair| match pair.as_array()? {
                        [k, v] => Some((from_answer(k)?, from_answer(v)?)),
                        _ => None,
                    })
                    .collect::<Option<_>>()?,
            ),
            // Dates and other types are outside the settings display.
            _ => return None,
        });
    }
    match value {
        Json::Array(items) => Some(Canon::List(
            items.iter().map(from_answer).collect::<Option<_>>()?,
        )),
        Json::Object(pairs) => Some(Canon::Map(
            pairs
                .iter()
                .map(|(k, v)| Some((Canon::Str(k.clone()), from_answer(v)?)))
                .collect::<Option<_>>()?,
        )),
        Json::Str(s) => Some(Canon::Str(s.clone())),
        Json::Bool(b) => Some(Canon::Bool(*b)),
        Json::Null => Some(Canon::Null),
        Json::Number(_) => None,
    }
}

fn map_get<'a>(map: &'a Canon, key: &str) -> Option<&'a Canon> {
    match map {
        Canon::Map(items) => items
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v),
        _ => None,
    }
}

fn map_text<'a>(map: &'a Canon, key: &str) -> Option<&'a str> {
    match map_get(map, key)? {
        Canon::Str(s) => Some(s),
        _ => None,
    }
}

/// Python's `repr()` of a string, for the plain ASCII strings it quotes
/// with `'` and no escapes; anything else returns None.
fn simple_repr(text: &str) -> Option<String> {
    text.chars()
        .all(|c| (' '..='~').contains(&c) && c != '\'' && c != '\\')
        .then(|| format!("'{text}'"))
}

/// Python's `str()` of a saved setting, including nested collections.
fn py_str(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(b) => (if *b { "True" } else { "False" }).into(),
        Canon::Int(n) => n.to_string(),
        Canon::Float(n) => careerbrew_reports::py_repr(*n),
        Canon::Str(s) => s.clone(),
        Canon::List(items) => {
            let parts = items.iter().map(setting_repr).collect::<Option<Vec<_>>>()?;
            format!("[{}]", parts.join(", "))
        }
        Canon::Map(items) => {
            let parts = items
                .iter()
                .map(|(key, value)| {
                    Some(format!("{}: {}", setting_repr(key)?, setting_repr(value)?))
                })
                .collect::<Option<Vec<_>>>()?;
            format!("{{{}}}", parts.join(", "))
        }
        _ => return None,
    })
}

fn setting_repr(value: &Canon) -> Option<String> {
    if let Canon::Str(text) = value {
        return Some(approvals::py_repr(text));
    }
    py_str(value)
}

/// The stored settings, when they are a map of distinct string keys (the
/// only shape `config.effective` and `set_value` handle the same way here).
fn stored_settings(store: &Store) -> Option<Canon> {
    let data = careerbrew_vault::settings::read_settings(store).ok()?;
    let Canon::Map(items) = &data else {
        return None;
    };
    let mut names: Vec<&str> = Vec::new();
    for (k, _) in items {
        let Canon::Str(k) = k else {
            return None;
        };
        if names.contains(&k.as_str()) {
            return None;
        }
        names.push(k);
    }
    Some(data)
}

fn config_show(ctx: &Ctx, store: &Store, terms: &[String]) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let settings = stored_settings(store)?;
    let Canon::List(rows) = settings_op("effective", &settings, "")? else {
        return None;
    };
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let rows = careerbrew_setup::team_settings::effective_rows(
        &vault,
        &settings,
        rows,
        ctx.team_defaults_present(),
    )?;
    let mut out = String::new();
    for row in &rows {
        let key = map_text(row, "key")?;
        let value = py_str(map_get(row, "value")?)?;
        let source = map_text(row, "source")?;
        let help = map_text(row, "help")?;
        out.push_str(&format!("{key:<18} {value:<24} {source:<14} {help}\n"));
    }
    if !out.is_ascii() && !super::unowned::utf8_stdout() {
        return None;
    }
    // One `say` per row. A row with a line break and a term to redact
    // goes to Python, before the event row is written.
    let out = if terms.is_empty() || out.lines().count() == rows.len() {
        crate::say_lines(&out, terms)
    } else {
        return None;
    };
    // `cli.main` names this run `config` (see `config_unset`).
    let ms = started.elapsed().as_millis() as u64;
    events::emit_command(&ctx.env.caps, "config", true, ms);
    Some(Outcome {
        stdout: out,
        stderr: String::new(),
        code: 0,
        emit_event: false,
    })
}

/// What `config.set_value` does, from the rust-02 `set` answer.
pub(super) enum SetPlan {
    /// `KeyError` or `ValueError` with its message: no lock, no read.
    Raised(&'static str, String),
    /// The parsed setting.
    Write(Canon),
}

pub(super) fn set_plan(key: &str, raw: &str) -> Option<SetPlan> {
    use careerbrew_setup::redaction::py_space;
    let invalid = |message| SetPlan::Raised("ValueError", format!("{key}: {message}"));
    match key {
        "standup_tz" => {
            return Some(match careerbrew_purevec::validate_timezone(raw.trim_matches(py_space)) {
                Ok(zone) => SetPlan::Write(Canon::Str(zone)),
                Err(_) => invalid("use an IANA time zone such as Europe/Berlin, or empty for the timezone setting"),
            });
        }
        "work_checkouts" => {
            let mut paths = Vec::new();
            for path in raw
                .split(',')
                .map(|path| path.trim_matches(py_space))
                .filter(|path| !path.is_empty())
            {
                if path != "careerbrew" && !path.starts_with('/') && !path.starts_with("~/") {
                    let head: String = path.chars().take(40).collect();
                    return Some(SetPlan::Raised("ValueError", format!(
                        "{key}: {}: use careerbrew (its own checkout) or a full path such as ~/apps/notes",
                        approvals::py_repr(&head))));
                }
                let path = Canon::Str(path.into());
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
            return Some(SetPlan::Write(Canon::List(paths)));
        }
        "work_signin_probe" => {
            let raw = raw.trim_matches(py_space);
            return Some(
                if raw.chars().count() > 500 || raw.contains(['\n', '\r', '\0']) {
                    invalid("use one line of at most 500 characters")
                } else if !raw.is_empty() && careerbrew_vault::cli::editor_argv(raw).is_err() {
                    invalid("the command has an unclosed quote")
                } else {
                    SetPlan::Write(Canon::Str(raw.into()))
                },
            );
        }
        "work_steps" => {
            let raw = if raw.trim_start_matches(py_space).starts_with('[') {
                careerbrew_vault::json_yaml::json_read(raw).ok()?
            } else {
                Canon::List(
                    raw.split(',')
                        .map(|step| step.trim_matches(py_space))
                        .filter(|step| !step.is_empty())
                        .map(|step| Canon::Str(step.into()))
                        .collect(),
                )
            };
            let parsed = careerbrew_workday::steps::validate(
                &careerbrew_setup::value::from_canon(&raw),
                "settings",
            );
            return Some(match (raw, parsed) {
                (Canon::List(items), Ok(steps)) => SetPlan::Write(Canon::List(
                    items
                        .into_iter()
                        .zip(steps)
                        .map(|(raw, step)| match raw {
                            Canon::Map(_) => Some(raw),
                            _ => Some(Canon::Str(step.get("step")?.as_str()?.into())),
                        })
                        .collect::<Option<Vec<_>>>()?,
                )),
                (_, Err(error)) => {
                    SetPlan::Raised("ValueError", format!("{key}: {}", error.message))
                }
                _ => return None,
            });
        }
        _ => {}
    }
    let mut extra = String::from(", \"key\": ");
    crate::render::py_string(key, &mut extra);
    extra.push_str(", \"raw\": ");
    crate::render::py_string(raw, &mut extra);
    let answer = settings_op("set", &Canon::Map(Vec::new()), &extra)?;
    if let Some(class) = map_text(&answer, "raised") {
        let class = match class {
            "KeyError" => "KeyError",
            "ValueError" => "ValueError",
            _ => return None,
        };
        return Some(SetPlan::Raised(
            class,
            map_text(&answer, "message")?.to_owned(),
        ));
    }
    // `refused: delegated` (a validator that calls workday modules or
    // tzdata) and any other shape go to Python.
    let value = map_get(&answer, "value")?.clone();
    Some(SetPlan::Write(value))
}

fn config_set(args: &Parsed, ctx: &Ctx, store: &Store) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let key = args.text("key")?;
    let raw = args.text("value")?;
    if !simple_id(key) || (!raw.is_ascii() && !super::unowned::utf8_stdout()) {
        return None;
    }
    // Python validates before it takes the lock or reads the file, so the
    // first answer uses no stored settings: an error reads nothing.
    let value = match set_plan(key, raw)? {
        SetPlan::Raised(class, message) => return config_set_error(ctx, class, &message),
        SetPlan::Write(value) => value,
    };
    let shown = py_str(&value)?;
    let line = format!("{key} = {shown} (saved to settings.yaml)\n");
    if !line.is_ascii() && !super::unowned::utf8_stdout() {
        return None;
    }
    let before = editable_settings(&ctx.root, store)?;
    edit_setting(&ctx.root, store, &before, key, Some(value))?;
    append_row(ctx, &row(&[("event", "config.set"), ("status", "ok")], &[]));
    let ms = started.elapsed().as_millis() as u64;
    events::emit_command(&ctx.env.caps, "config", true, ms);
    Some(Outcome {
        stdout: line,
        stderr: String::new(),
        code: 0,
        emit_event: false,
    })
}

/// `telemetry off`: `telemetry.set_consent("no")`, which is
/// `config.set_value("telemetry_consent", "no")` and nothing else, then the
/// fixed line. The shared settings writer validates the file before the lock.
fn telemetry_off(ctx: &Ctx, store: &Store) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let before = editable_settings(&ctx.root, store)?;
    edit_setting(
        &ctx.root,
        store,
        &before,
        "telemetry_consent",
        Some(Canon::Str("no".into())),
    )?;
    append_row(ctx, &row(&[("event", "config.set"), ("status", "ok")], &[]));
    let ms = started.elapsed().as_millis() as u64;
    events::emit_command(&ctx.env.caps, "telemetry.off", true, ms);
    Some(Outcome {
        stdout: "telemetry off: nothing is sent\n".to_owned(),
        stderr: String::new(),
        code: 0,
        emit_event: false,
    })
}

/// `cli.main` on a `KeyError` or `ValueError`: `error: <str(exc)>`, one
/// `cli.error` row, exit 2, and no `cli.run` row.
fn config_set_error(ctx: &Ctx, class: &str, message: &str) -> Option<Outcome> {
    let (shown, id) = match class {
        // `str(KeyError(m))` is `repr(m)`.
        "KeyError" => (simple_repr(message)?, "keyerror"),
        _ => (message.to_owned(), "valueerror"),
    };
    let stdout = format!("error: {shown}\n");
    if !stdout
        .chars()
        .all(|c| c == '\n' || (' '..='~').contains(&c))
    {
        return None;
    }
    append_row(
        ctx,
        &row(
            &[("command", "config"), ("error", id), ("event", "cli.error")],
            &[("via", ctx.env.caps.via)],
        ),
    );
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

// ---------- approvals ----------

/// The runtime of a read: nothing reads a clock, an id or the event log.
struct ReadRuntime;

impl Runtime for ReadRuntime {
    fn now(&self) -> String {
        String::new()
    }
    fn new_id(&self) -> String {
        String::new()
    }
    fn emit(&self, _: &str, _: &str) -> Result<(), ReceiptError> {
        Ok(())
    }
}

/// The validated records, as `approvals._records()`.
fn records(store: &Store) -> Option<Vec<Out>> {
    let loaded = Receipts::new(store, &ReadRuntime).load().ok()?;
    approvals::validate_records(&Rules::python(), &loaded).ok()
}

fn field<'a>(record: &'a Out, key: &str) -> Option<&'a Out> {
    match record {
        Out::Dict(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

fn text<'a>(record: &'a Out, key: &str) -> Option<&'a str> {
    match field(record, key) {
        Some(Out::Str(s)) => Some(s),
        _ => None,
    }
}

fn approvals_list(store: &Store) -> Option<Outcome> {
    let items = records(store)?;
    let mut out = String::new();
    for item in &items[items.len().saturating_sub(20)..] {
        let (id, status, title) = (
            text(item, "id")?,
            text(item, "status")?,
            text(item, "title")?,
        );
        out.push_str(&format!("{id}  {status:<9} {title}\n"));
    }
    ok(out, 0)
}

fn approvals_guidance(store: &Store) -> Option<Outcome> {
    let rows = Receipts::new(store, &ReadRuntime)
        .guidance(approvals::GUIDANCE_MAX)
        .ok()?;
    if rows.is_empty() {
        return ok(
            "no notes yet: a note on an approval decision becomes guidance agents read before they ask again\n"
                .into(),
            0,
        );
    }
    let mut out = format!(
        "{} note(s) from your decisions, newest first; agents see them when they ask:\n",
        rows.len()
    );
    for g in &rows {
        let (status, title, note) = (text(g, "status")?, text(g, "title")?, text(g, "note")?);
        out.push_str(&format!("- {status}: {title} · {note}\n"));
    }
    ok(out, 0)
}

/// An id whose Python `repr` is just the id in single quotes.
fn simple_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn approvals_show(args: &Parsed, ctx: &Ctx, store: &Store) -> Option<Outcome> {
    let id = args.text("id")?;
    let item = match Receipts::new(store, &ReadRuntime).get(id) {
        Ok(item) => item,
        Err(ReceiptError::Store(_)) => return None,
        Err(ReceiptError::Policy(error)) => {
            let class = match error.class {
                "ApprovalRecordError" => "approvalrecorderror",
                "KeyError" if simple_id(id) => "keyerror",
                _ => return None,
            };
            append_row(
                ctx,
                &row(
                    &[
                        ("command", "approvals.show"),
                        ("error", class),
                        ("event", "cli.error"),
                    ],
                    &[("via", ctx.env.caps.via)],
                ),
            );
            return Some(Outcome {
                stdout: format!("error: {}\n", error.message),
                stderr: String::new(),
                code: 2,
                emit_event: false,
            });
        }
    };
    let item = &item;
    let (status, title) = (text(item, "status")?, text(item, "title")?);
    let mut out = format!("{id} {status}: {title}");
    match field(item, "note") {
        Some(Out::Str(note)) if !note.is_empty() => out.push_str(&format!(" · note: {note}")),
        Some(note) if note.truthy() => return None,
        _ => {}
    }
    out.push('\n');
    ok(out, if status == "approved" { 0 } else { 1 })
}

/// The clock `approvals.decide` stamps with:
/// `calendar.now_utc().isoformat(timespec="seconds")`. Served only for an
/// unset `CAREERBREW_NOW` or a whole-second ISO value, and a `timezone`
/// setting the native zone reader resolves to the same name.
fn decide_stamp(store: &Store, root: &Path) -> Option<String> {
    match std::env::var("CAREERBREW_NOW") {
        Err(std::env::VarError::NotPresent) => {}
        Ok(value) if pinned_form(&value) => {}
        _ => return None,
    }
    let settings = careerbrew_vault::settings::read_settings(store).ok()?;
    let Canon::Map(items) = &settings else {
        return None;
    };
    let configured = match items
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == "timezone"))
        .map(|(_, v)| v)
    {
        None | Some(Canon::Null) => None,
        Some(Canon::Str(zone)) if zone.is_empty() => None,
        Some(Canon::Str(zone)) => Some(zone.clone()),
        Some(_) => return None,
    };
    if let Some(zone) = configured {
        if careerbrew_tutor::local_zone(root).name() != zone {
            return None;
        }
    }
    // The teacher clock panics on a pinned wall time that does not exist
    // (a DST gap); that run goes to Python.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let stamp = std::panic::catch_unwind(|| careerbrew_teacher::stamp(root));
    std::panic::set_hook(hook);
    stamp
        .ok()
        .filter(|s| s.len() == 25 && s.ends_with("+00:00"))
}

/// `YYYY-MM-DDTHH:MM:SS`, optionally with `Z` or `+HH:MM` / `-HH:MM`.
fn pinned_form(value: &str) -> bool {
    let b = value.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    let base = b.len() >= 19
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19);
    base && match &b[19..] {
        [] | [b'Z'] => true,
        [sign, ..] if b.len() == 25 && matches!(sign, b'+' | b'-') => {
            digits(20..22) && b[22] == b':' && digits(23..25)
        }
        _ => false,
    }
}

/// The decide runtime: the stamp read before the lock, and the
/// `approvals.decide` row appended after the lock is released.
struct DecideRuntime<'a> {
    stamp: String,
    ctx: &'a Ctx<'a>,
}

impl Runtime for DecideRuntime<'_> {
    fn now(&self) -> String {
        self.stamp.clone()
    }
    fn new_id(&self) -> String {
        String::new()
    }
    fn emit(&self, event: &str, status: &str) -> Result<(), ReceiptError> {
        append_row(self.ctx, &row(&[("event", event), ("status", status)], &[]));
        Ok(())
    }
}

/// The request runtime: a fresh id, the stamp read before the lock, and
/// the `approvals.request` row appended after the lock is released.
struct RequestRuntime<'a> {
    stamp: String,
    id: String,
    ctx: &'a Ctx<'a>,
}

impl Runtime for RequestRuntime<'_> {
    fn now(&self) -> String {
        self.stamp.clone()
    }
    fn new_id(&self) -> String {
        self.id.clone()
    }
    fn emit(&self, event: &str, status: &str) -> Result<(), ReceiptError> {
        append_row(self.ctx, &row(&[("event", event), ("status", status)], &[]));
        Ok(())
    }
}

/// Eight random hex digits, as `uuid.uuid4().hex[:8]`.
fn random_id() -> Option<String> {
    use std::io::Read;
    let mut bytes = [0u8; 4];
    std::fs::File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// `approvals request` with a title: the lines `cmd_approvals_request`
/// says, before redaction. Refuses before any write when the stored
/// requests or the clock are not ones this handler reads as Python does.
pub(super) fn approvals_request_lines(args: &Parsed, ctx: &Ctx) -> Option<Vec<String>> {
    let title = args.text("title")?;
    let detail = args.text("detail")?;
    let by = args.text("by")?;
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let path = ctx.root.join("approvals.json");
    // Receipts::load may create a key. Verify a sealed record first so
    // a missing or incorrect key cannot change the home before refusal.
    if store.encryption_enabled() && std::fs::symlink_metadata(&path).is_ok() {
        store.read_bytes(&path, false).ok()?;
    }
    let stamp = decide_stamp(&store, &ctx.root)?;
    let loaded = Receipts::new(&store, &ReadRuntime).load().ok()?;
    // A new request is pending, so it adds no note: the notes read now are
    // the notes after the write. A note that is not text goes to Python.
    let mut notes = Vec::new();
    for rule in &approvals::guidance(&Rules::python(), &loaded, 5).ok()? {
        notes.push(format!(
            "  - {}: {} · {}",
            text(rule, "status")?,
            text(rule, "title")?,
            text(rule, "note")?
        ));
    }
    store.prepare_write_key().ok()?;
    let id = random_id()?;
    let mut lines = vec![format!("approval {id} is waiting for the owner (teacher mode or `careerbrew approvals decide`). Check it with `careerbrew approvals show {id}` and act only if approved.")];
    if !notes.is_empty() {
        lines.push("the owner's notes on past requests (follow them):".to_owned());
        lines.append(&mut notes);
    }
    let runtime = RequestRuntime { stamp, id, ctx };
    Receipts::new(&store, &runtime)
        .request(title, detail, by)
        .ok()?;
    Some(lines)
}

fn approvals_decide(args: &Parsed, ctx: &Ctx, store: &Store) -> Option<Outcome> {
    // `cli._owner_terminal`; `actions.OWNER_UI` is set only in the web app.
    if !ctx.owner_input() {
        return ok(
            "only you set goals: run this in your own terminal, or use Goals in the web app\n"
                .into(),
            1,
        );
    }
    let id = args.text("id")?;
    let decision = args.text("decision")?;
    let note = match args.get("note") {
        crate::args::Value::Text(note) => note.as_str(),
        _ => return None,
    };
    // Receipts::load may create a key. Verify a sealed record first so
    // a missing or incorrect key cannot change the home before refusal.
    if store.encryption_enabled() {
        store
            .read_bytes(&ctx.root.join("approvals.json"), false)
            .ok()?;
    }
    let stamp = decide_stamp(store, &ctx.root)?;
    let loaded = Receipts::new(store, &ReadRuntime).load().ok()?;
    approvals::decide_items_with(&Rules::python(), &loaded, id, decision, note, || {
        stamp.clone()
    })
    .ok()?;
    store.prepare_write_key().ok()?;
    let runtime = DecideRuntime { stamp, ctx };
    let decided = Receipts::new(store, &runtime)
        .decide(id, decision, note)
        .ok()?;
    let (id, status) = (text(&decided, "id")?, text(&decided, "status")?);
    ok(format!("{id} {status}\n"), 0)
}
