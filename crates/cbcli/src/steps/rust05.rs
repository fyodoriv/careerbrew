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
//! resolve the way Python does, a non-string printed value or settings
//! outside the shared YAML reader. Receipt storage errors stop the command
//! with recovery instructions.
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::{events, Outcome};
use careerbrew_policy::approvals;
use careerbrew_policy::vectors::Out;
use careerbrew_policy::Rules;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::pyyaml_read::NoValue;
use careerbrew_vault::receipts::{ReceiptError, Receipts, Runtime};
use careerbrew_vault::settings::rewrite_preflight;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use careerbrew_web::consent::Failed;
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
    if name == "config.show" {
        if let Some(broken) = broken_plugin(ctx, "config", &vault_context()?) {
            return Some(broken);
        }
    }
    let terms = ctx.say_terms()?;
    let vault = vault_context()?;
    let store = vault.store();
    // How the command's `say` calls split its text (`super::said`). A list
    // has one call per record and a record's text may hold a line break, so
    // those two use the guarded form; they write no record before it.
    let (out, how) = match name {
        // Redacted inside, before its event row.
        "config.show" => return config_show(ctx, &store, &terms),
        "config.set" => (config_set(args, ctx, &store, &terms)?, Said::One),
        "config.unset" => (config_unset(args, ctx, &store, &terms)?, Said::One),
        "telemetry.off" => (telemetry_off(ctx, &store)?, Said::One),
        "approvals.list" => (approvals_list(ctx, &store)?, Said::Unknown),
        "approvals.guidance" => (approvals_guidance(ctx, &store)?, Said::Unknown),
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
    // PyYAML skips the mark that some editors put first.
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let value =
        careerbrew_vault::json_yaml::settings_for_edit_with_decimals(&text.replace("\r\n", "\n"))
            .ok()?;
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
    edit_setting_checked(root, store, Some(before), key, change)?.ok()
}

pub(super) fn edit_setting_checked(
    root: &Path,
    store: &Store,
    expected: Option<&[(Canon, Canon)]>,
    key: &str,
    change: Option<Canon>,
) -> Option<Result<(), ()>> {
    // Keep the read-only preflight for unsupported shapes. Ordinary settings
    // commands choose the final value only after acquiring Python's lock.
    settings_text(editable_settings(root, store)?, key, change.clone())?;
    let path = root.join("settings.yaml");
    Some(
        careerbrew_vault::lock::with_lock(&path, || {
            write_locked(root, store, expected, key, change)
        })
        .unwrap_or(Err(())),
    )
}

/// The read, check and write of one setting, for a holder of the lock.
fn write_locked(
    root: &Path,
    store: &Store,
    expected: Option<&[(Canon, Canon)]>,
    key: &str,
    change: Option<Canon>,
) -> Result<(), ()> {
    let current = editable_settings(root, store).ok_or(())?;
    if expected.is_some_and(|before| current != before) {
        return Err(());
    }
    if let Some(text) = settings_text(current, key, change).ok_or(())? {
        let path = root.join("settings.yaml");
        store.write_text(&path, &text).map_err(|_| ())?;
    }
    Ok(())
}

fn not_saved(ctx: &Ctx, command: &str, failed: &Failed) -> Outcome {
    let text = failed.text().unwrap_or_else(|| SETTING_RETRY.to_owned());
    super::rust14::cli_error(ctx, command, "oserror", &text)
}

fn settings_text(
    mut items: Vec<(Canon, Canon)>,
    key: &str,
    change: Option<Canon>,
) -> Option<Option<String>> {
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
    if write {
        Some(Some(crate::pyyaml::safe_dump(&Canon::Map(items))?))
    } else {
        Some(None)
    }
}

pub(super) const SETTING_RETRY: &str =
    "could not save settings.yaml; check the settings file and local data key, then retry";

const CONSENT: &str = "telemetry_consent";

/// Save the answer (None removes it) with the consent step around it, all
/// under the settings lock. `after` writes the row of the save. None hands an
/// unsupported settings file to Python.
pub(super) fn save_answer(
    root: &Path,
    store: &Store,
    expected: Option<&[(Canon, Canon)]>,
    value: Option<Canon>,
    open: bool,
    after: impl FnOnce(),
) -> Option<Result<(), Failed>> {
    settings_text(editable_settings(root, store)?, CONSENT, value.clone())?;
    let path = root.join("settings.yaml");
    let now = match &value {
        Some(Canon::Str(answer)) => answer.clone(),
        _ => String::new(),
    };
    let saved = careerbrew_vault::lock::with_lock(&path, || {
        let current = editable_settings(root, store).ok_or(Failed::Save)?;
        let was = careerbrew_web::consent::answer(&current).to_owned();
        careerbrew_web::consent::around(store, root, &was, &now, open, || {
            let written = write_locked(root, store, expected, CONSENT, value).is_ok();
            if written {
                after();
            }
            written
        })
    });
    Some(saved.unwrap_or(Err(Failed::Save)))
}

pub(super) fn settings_refusal(message: String) -> Outcome {
    Outcome {
        stdout: format!("{message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    }
}

fn config_unset(args: &Parsed, ctx: &Ctx, store: &Store, terms: &[String]) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let key = args.text("key")?;
    if let Err(message) = rewrite_preflight(&ctx.root, store)? {
        return Some(settings_refusal(message));
    }
    let saved = if key == CONSENT {
        save_answer(&ctx.root, store, None, None, false, || {})?
    } else {
        edit_setting_checked(&ctx.root, store, None, key, None)?.map_err(|()| Failed::Save)
    };
    if let Err(failed) = saved {
        return Some(not_saved(ctx, "config", &failed));
    }
    // `cli.main` names this run `config` (the subparser's dest is `action`,
    // not `sub`), so the row is written here, not by `main`.
    let ms = started.elapsed().as_millis() as u64;
    events::emit_command(&ctx.env.caps, "config", true, ms);
    Some(Outcome {
        stdout: choice_line(key, "", "", terms, |name, _, _| {
            format!("{name} back to its default\n")
        }),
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

/// Python's `str()` of a saved setting, including nested collections.
pub(super) fn py_str(value: &Canon) -> Option<String> {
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

/// Diagnose a damaged team file before reporting a generic manifest error.
/// Unsupported YAML can still be valid in PyYAML.
pub(super) fn broken_plugin(
    ctx: &Ctx,
    command: &str,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Outcome> {
    if vault.root != ctx.root || !ctx.root.join("plugins.lock.json").is_file() {
        return None;
    }
    let error = careerbrew_setup::plugins::installed_in(vault, true).err()?;
    if !error.message.contains(" has an invalid manifest: ") {
        return None;
    }
    let installed = careerbrew_setup::plugins::installed_in(vault, false).ok()?;
    if let Some(problem) = careerbrew_setup::plugins::team_file_problem(vault, None) {
        super::rust04::error_row(ctx, command, "pluginerror");
        let message = super::machine_facts::terms_for(ctx, &installed)
            .map(|terms| careerbrew_policy::outputs::redact_union(&problem, &terms))
            .unwrap_or_else(|| "error: cannot check private terms (fix: restore the plugin and its team settings file from a backup). Nothing was changed.".into());
        return Some(Outcome {
            stdout: String::new(),
            stderr: format!("{message}\n"),
            code: 1,
            emit_event: false,
        });
    }
    for plugin in installed {
        let Some(team) = plugin.manifest["team_settings"].as_str() else {
            continue;
        };
        if let Ok(text) = std::fs::read_to_string(plugin.root.join(team)) {
            // A text PyYAML raises on stays an invalid manifest, as there.
            if let Err(NoValue::Refused(_)) = careerbrew_vault::pyyaml_read::read(&text) {
                return crate::handover::blame("team settings file uses a YAML form");
            }
        }
    }
    super::rust04::error_row(ctx, command, "pluginerror");
    Some(Outcome {
        stdout: String::new(),
        stderr: format!("error: {}\n", error.message),
        code: 1,
        emit_event: false,
    })
}

// These settings have multiword choices. Keep the spellings a person
// types in `config set` in the help, separate from the current value.
fn choice_line(
    key: &str,
    value: &str,
    help: &str,
    terms: &[String],
    line: impl Fn(&str, &str, &str) -> String,
) -> String {
    use careerbrew_web::label;
    let choices = careerbrew_purevec::fixed_choices(key);
    let multiword = |id: &&str| id.contains(['-', '_', '.']);
    if !choices.iter().any(multiword) {
        return line(key, value, help);
    }
    // A private term can span the key and value. Preserve that match
    // for the caller's whole-line redaction before changing any spelling.
    if !terms.is_empty() {
        let original = line(key, value, help);
        if careerbrew_policy::outputs::redact(&original, terms) != original {
            return original;
        }
    }
    let typed = |id: &str| format!("{} [{id}]", label(id));
    let shown = if choices.contains(&value) && multiword(&value) {
        label(value)
    } else {
        value.to_owned()
    };
    let mut help = help.to_owned();
    for id in choices.iter().copied().filter(multiword) {
        help = help.replace(id, &typed(id));
    }
    line(&typed(key), &shown, &help)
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
    let rows = careerbrew_setup::team_settings::effective_rows(&vault, &settings, rows)?;
    let width = rows
        .iter()
        .filter_map(|row| map_text(row, "key"))
        .map(|key| choice_line(key, "", "", &[], |name, _, _| name.to_owned()).len())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for row in &rows {
        let key = map_text(row, "key")?;
        let value = py_str(map_get(row, "value")?)?;
        let source = map_text(row, "source")?;
        let help = map_text(row, "help")?;
        let line = choice_line(key, &value, help, terms, |key, value, help| {
            format!("{key:<width$} {value:<24} {source:<14} {help}")
        });
        if !line.is_ascii() && !super::unowned::utf8_stdout() {
            return None;
        }
        out.push_str(&super::say_text(&line, terms));
    }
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
    use careerbrew_web::setting_values::{self, Checked};
    if matches!(
        key,
        "standup_tz"
            | "work_checkouts"
            | "work_signin_probe"
            | "work_steps"
            | "jobs_weakest_first"
            | "jobs_last_funnel"
            | "indie_session_model"
    ) {
        return match setting_values::check(key, raw)? {
            Checked::Value(value) => Some(SetPlan::Write(value)),
            Checked::Refused(message) => {
                // Python reports the missing comma or closing bracket at EOF.
                // Only translate a list that one closing bracket repairs.
                let message = if key == "work_steps"
                    && raw
                        .trim_start()
                        .strip_prefix('[')
                        .is_some_and(|tail| !tail.trim().is_empty())
                    && careerbrew_vault::json_yaml::is_python_json(&format!("{raw}]"))
                {
                    let line = raw.matches('\n').count() + 1;
                    let column = raw.rsplit('\n').next()?.chars().count() + 1;
                    let offset = raw.chars().count();
                    format!("Expecting ',' delimiter: line {line} column {column} (char {offset})")
                } else {
                    message
                };
                Some(SetPlan::Raised("ValueError", format!("{key}: {message}")))
            }
            Checked::Unknown => None,
        };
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

fn config_set(args: &Parsed, ctx: &Ctx, store: &Store, terms: &[String]) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let key = args.text("key")?;
    let raw = args.text("value")?;
    // Any other key is not a known setting: `set_plan` answers Python's error.
    if !(key.is_ascii() && raw.is_ascii() || super::unowned::utf8_stdout()) {
        return None;
    }
    // Python validates before it takes the lock or reads the file, so the
    // first answer uses no stored settings: an error reads nothing.
    let value = match set_plan(key, raw)? {
        SetPlan::Raised(class, message) => return config_set_error(ctx, class, &message),
        SetPlan::Write(value) => value,
    };
    let shown = py_str(&value)?;
    let line = choice_line(key, &shown, "", terms, |name, display, _| {
        format!("{name} = {display} (saved to settings.yaml)\n")
    });
    if !line.is_ascii() && !super::unowned::utf8_stdout() {
        return None;
    }
    if let Err(message) = rewrite_preflight(&ctx.root, store)? {
        return Some(settings_refusal(message));
    }
    // The rankings came from Python: keep a file with a second mark there.
    if key.starts_with("jobs_") {
        let text = store
            .read_text(&ctx.root.join("settings.yaml"), None, false)
            .ok()?;
        if text.is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text)) {
            return None;
        }
    }
    let after = || append_row(ctx, &row(&[("event", "config.set"), ("status", "ok")], &[]));
    let saved = if key == CONSENT {
        let open = shown == "yes" && super::rust24::consent_open(ctx)?;
        save_answer(&ctx.root, store, None, Some(value), open, after)?
    } else {
        let saved = edit_setting_checked(&ctx.root, store, None, key, Some(value))?;
        saved.map(|()| after()).map_err(|()| Failed::Save)
    };
    if let Err(failed) = saved {
        return Some(not_saved(ctx, "config", &failed));
    }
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
    if let Err(message) = rewrite_preflight(&ctx.root, store)? {
        return Some(settings_refusal(message));
    }
    let no = Some(Canon::Str("no".into()));
    let after = || append_row(ctx, &row(&[("event", "config.set"), ("status", "ok")], &[]));
    if let Err(failed) = save_answer(&ctx.root, store, None, no, false, after)? {
        return Some(not_saved(ctx, "telemetry.off", &failed));
    }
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
        "KeyError" => (careerbrew_policy::approvals::py_repr(message), "keyerror"),
        _ => (message.to_owned(), "valueerror"),
    };
    let stdout = format!("error: {shown}\n");
    super::unowned::printable(stdout.clone())?;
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

const RECEIPT_RECOVERY: &str =
    "could not access approvals.json; check the receipt file, its lock and the local data key, then retry";

fn receipt_paths_ok(root: &Path, writing: bool) -> bool {
    let path = root.join("approvals.json");
    super::regular_or_missing(&path)
        && (!writing || super::regular_or_missing(&careerbrew_vault::lock::lock_path(&path)))
}

fn receipt_error(ctx: &Ctx, command: &str, error: ReceiptError) -> Outcome {
    if matches!(
        error,
        ReceiptError::Store(careerbrew_vault::atomic::StoreError::Vault)
    ) {
        if let Ok(vault) = careerbrew_vault::transfer::Context::from_env() {
            let key = vault.key_file.display();
            let message = if vault.key_file.is_file() {
                format!("cannot decrypt a data file: the key at {key} is not the one it was written with (fix: restore the key from your password manager)")
            } else {
                format!("the key at {key} is missing but data files are encrypted (fix: restore the key from your password manager)")
            };
            if let Some(outcome) = ctx.python_error(command, "vaulterror", &message) {
                return outcome;
            }
        }
    }
    let ReceiptError::Policy(error) = error else {
        return super::recovery(RECEIPT_RECOVERY);
    };
    let class = match error.class {
        "ApprovalRecordError" => "approvalrecorderror",
        "KeyError" => "keyerror",
        "ValueError" => "valueerror",
        _ => return super::recovery(RECEIPT_RECOVERY),
    };
    super::rust14::cli_error(ctx, command, class, &error.message)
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

fn approvals_list(ctx: &Ctx, store: &Store) -> Option<Outcome> {
    if !receipt_paths_ok(&ctx.root, false) {
        return Some(super::recovery(RECEIPT_RECOVERY));
    }
    let items = Receipts::new(store, &ReadRuntime)
        .load()
        .and_then(|loaded| Ok(approvals::validate_records(&Rules::python(), &loaded)?));
    let items = match items {
        Ok(items) => items,
        Err(error) => return Some(receipt_error(ctx, "approvals.list", error)),
    };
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

fn approvals_guidance(ctx: &Ctx, store: &Store) -> Option<Outcome> {
    if !receipt_paths_ok(&ctx.root, false) {
        return Some(super::recovery(RECEIPT_RECOVERY));
    }
    let rows = match Receipts::new(store, &ReadRuntime).guidance(approvals::GUIDANCE_MAX) {
        Ok(rows) => rows,
        Err(error) => return Some(receipt_error(ctx, "approvals.guidance", error)),
    };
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

fn approvals_show(args: &Parsed, ctx: &Ctx, store: &Store) -> Option<Outcome> {
    let id = args.text("id")?;
    if !receipt_paths_ok(&ctx.root, false) {
        return Some(super::recovery(RECEIPT_RECOVERY));
    }
    let item = match Receipts::new(store, &ReadRuntime).get(id) {
        Ok(item) => item,
        Err(error) => return Some(receipt_error(ctx, "approvals.show", error)),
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
    match careerbrew_vault::clock::read() {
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

/// Check request storage before saving a receipt or printing its id.
pub(super) fn approvals_request(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let title = args.text("title")?;
    let detail = args.text("detail")?;
    let by = args.text("by")?;
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let error = |error| {
        super::said(
            receipt_error(ctx, "approvals.request", error),
            terms,
            Said::One,
        )
    };
    if !receipt_paths_ok(&ctx.root, true) {
        return super::said(super::recovery(RECEIPT_RECOVERY), terms, Said::One);
    }
    let stamp = decide_stamp(&store, &ctx.root)?;
    let guidance = match Receipts::new(&store, &ReadRuntime).guidance(5) {
        Ok(guidance) => guidance,
        Err(failure) => return error(failure),
    };
    // A new request is pending, so it adds no note: the notes read now are
    // the notes after the write. A note that is not text goes to Python.
    let mut notes = Vec::new();
    for rule in &guidance {
        notes.push(format!(
            "  - {}: {} · {}",
            text(rule, "status")?,
            text(rule, "title")?,
            text(rule, "note")?
        ));
    }
    let id = random_id()?;
    let mut lines = vec![format!("approval {id} is waiting for the owner (teacher mode or `careerbrew approvals decide`). Check it with `careerbrew approvals show {id}` and act only if approved.")];
    if !notes.is_empty() {
        lines.push("the owner's notes on past requests (follow them):".to_owned());
        lines.append(&mut notes);
    }
    let runtime = RequestRuntime { stamp, id, ctx };
    if let Err(failure) = Receipts::new(&store, &runtime).request(title, detail, by) {
        return error(failure);
    }
    ok(
        lines
            .iter()
            .map(|line| super::say_text(line, terms))
            .collect(),
        0,
    )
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
    if !receipt_paths_ok(&ctx.root, true) {
        return Some(super::recovery(RECEIPT_RECOVERY));
    }
    let error = |error| Some(receipt_error(ctx, "approvals.decide", error));
    if let Err(failure) = Receipts::new(store, &ReadRuntime).load() {
        return error(failure);
    }
    let stamp = decide_stamp(store, &ctx.root)?;
    let runtime = DecideRuntime { stamp, ctx };
    let decided = match Receipts::new(store, &runtime).decide(id, decision, note) {
        Ok(decided) => decided,
        Err(failure) => return error(failure),
    };
    let (id, status) = (text(&decided, "id")?, text(&decided, "status")?);
    ok(format!("{id} {status}\n"), 0)
}
