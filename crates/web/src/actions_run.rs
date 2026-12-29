//! `POST /api/actions/<name>` (rust-29m): Python's `actions.run` as the
//! web app's Actions view calls it.
//!
//! Every refusal `actions.run` and `server.post` make before the handler
//! runs is answered here: an unknown action, a terminal-only one, a missing
//! confirm, `values` that is not an object, and each `argv_for` check.
//! A run itself goes to the native CLI binary (`careerbrew-native`) for every
//! action the console script runs there: the same argv, `--yes` from the
//! confirm, the output captured, the exit code passed on. The child logs its
//! own `cli.run` row with via `ui` (`CAREERBREW_NATIVE_VIA`), as Python's
//! `ran_via` does under `OWNER_UI`. It also gets the owner's view, as under
//! `OWNER_UI`: the server writes its stored web token to the child's stdin.
//!
//! The child reads the same argv that `argv_for` builds, `--flag=value` and
//! `--` included, with the native copy of argparse.
//!
//! None means "not this shape": the front forwards the request to Python.
//! It is returned only before anything was written: for an action Python
//! runs, for an owner action when no web token is stored, and when the binary
//! refuses with exit 64 (it writes nothing then). A server with a pinned
//! token stores one before its first owner action, so that the binary has the
//! same proof there (#2069).

use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_career::py::list_repr;
use careerbrew_policy::text::{is_decimal, strip};
use serde_json::{Map, Value};
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The registry Python's `actions.catalog()` reads.
const REGISTRY: &str = include_str!("../../cbcli/registry/registry.json");

/// Keep the same number of characters as Python’s actions.run.
const OUTPUT_KEEP: usize = 20_000;

/// The native CLI's "hand this to Python" exit code.
const UNSUPPORTED: i32 = 64;

/// Each action's route: `<action> <python|native>`.
const ROUTES: &str = include_str!("../../../config/native-routes.txt");

/// The console script's route for one action: `CAREERBREW_ROUTE_<ACTION>`
/// (`native` or `python`, the rollback switch) wins over the route file.
fn native_launch(name: &str) -> bool {
    launch_with(name, |key| std::env::var(key).ok())
}

fn launch_with(name: &str, get: impl Fn(&str) -> Option<String>) -> bool {
    let suffix: String = name
        .to_uppercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let wanted = get(&format!("CAREERBREW_ROUTE_{suffix}"))
        .map(|mode| mode.trim().to_ascii_lowercase())
        .filter(|mode| mode == "native" || mode == "python");
    let route = wanted.as_deref().or_else(|| {
        ROUTES
            .lines()
            .filter_map(|line| line.split_once(' '))
            .find(|(action, _)| *action == name)
            .map(|(_, route)| route)
    });
    route == Some("native")
}

/// Actions that print the same with or without the owner's view, so they run
/// even when no web token is stored.
pub const OWNER_FREE: &[&str] = &[
    "config.show",
    "config.set",
    "config.unset",
    "approvals.list",
    "machine.show",
    "plugin.list",
    "plugin.verify",
    "connectors.list",
    "data.status",
    "backup.create",
    "backup.verify",
    "backup.restore",
];

/// `v in (None, "", [], False)`: `0 == False` and `0.0 == False` too.
fn missing(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(_) => false,
    }
}

/// Python's truthiness of a JSON value (`bool(body.get("confirm"))`).
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// A text `int()` or `float()` reads differently from a plain ASCII
/// pattern: whitespace, `_`, non-ASCII digits, or the digit limit.
pub(crate) fn undecided(s: &str) -> bool {
    !s.is_ascii() || s.len() > 4000 || s.bytes().any(|b| b.is_ascii_whitespace() || b == b'_')
}

/// `int(s)` for an ASCII text with no space and no `_`.
pub(crate) fn int_text(s: &str) -> bool {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// `float(s)` for an ASCII text with no space and no `_`.
pub(crate) fn float_text(s: &str) -> bool {
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let lower = body.to_ascii_lowercase();
    if ["inf", "infinity", "nan"].contains(&lower.as_str()) {
        return true;
    }
    let (mantissa, exponent) = match lower.split_once('e') {
        Some((m, e)) => (m, Some(e)),
        None => (lower.as_str(), None),
    };
    let (whole, frac) = match mantissa.split_once('.') {
        Some((w, f)) => (w, f),
        None => (mantissa, ""),
    };
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = digits(whole) && digits(frac) && !(whole.is_empty() && frac.is_empty());
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    mantissa_ok && exponent_ok
}

/// Python's `str(x)`; None for a list or an object, which no field takes.
fn py_str(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        Value::Number(n) => n.as_f64().map(careerbrew_career::py::float_repr),
        Value::Bool(b) => Some(if *b { "True" } else { "False" }.into()),
        Value::Null => Some("None".into()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

/// True where Python's `int(text)` (`whole`) or `float(text)` reads it:
/// space around it, `_` between digits, and any decimal digit.
pub(crate) fn number_text(text: &str, whole: bool) -> bool {
    let chars: Vec<char> = strip(text)
        .chars()
        .map(|c| {
            if !c.is_ascii() && is_decimal(c) {
                '0'
            } else {
                c
            }
        })
        .collect();
    let digit = |at: Option<usize>| {
        at.and_then(|at| chars.get(at))
            .is_some_and(char::is_ascii_digit)
    };
    if chars
        .iter()
        .enumerate()
        .any(|(i, c)| *c == '_' && !(digit(i.checked_sub(1)) && digit(Some(i + 1))))
    {
        return false;
    }
    let plain: String = chars.iter().filter(|c| **c != '_').collect();
    if whole {
        // `int()` stops at 4300 digits; `float()` has no limit.
        int_text(&plain) && plain.trim_start_matches(['+', '-']).len() <= 4300
    } else {
        float_text(&plain)
    }
}

/// `int(str(x))` (`whole`) or `float(x)` for one item.
fn number_check(item: &Value, whole: bool) -> bool {
    match item {
        Value::Number(n) => !whole || n.is_i64() || n.is_u64(),
        Value::String(s) => number_text(s, whole),
        // `float(True)` is 1.0; `int("True")` fails.
        Value::Bool(_) => !whole,
        Value::Null | Value::Array(_) | Value::Object(_) => false,
    }
}

fn field<'a>(row: &'a Value, key: &str) -> Option<&'a Value> {
    row.as_object()?.get(key)
}

fn text_of<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    field(row, key)?.as_str()
}

/// The argv `argv_for` builds, split where `--yes` goes.
#[derive(Default)]
struct Argv {
    shown: Vec<String>,
    positional: Vec<String>,
}

fn refused(message: String) -> Option<Answer> {
    Some(Err((400, message)))
}

/// `argv_for(action, values)`: Ok(argv), a refusal, or None to forward.
fn argv_for(
    action: &Value,
    name: &str,
    values: &Map<String, Value>,
) -> Result<Argv, Option<Answer>> {
    let args = field(action, "args")
        .and_then(Value::as_array)
        .ok_or(None)?;
    let known = args
        .iter()
        .map(|a| text_of(a, "name"))
        .collect::<Option<Vec<_>>>()
        .ok_or(None)?;
    let mut unknown = values
        .keys()
        .filter(|k| !known.contains(&k.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        let shown = list_repr(&unknown);
        return Err(refused(format!("unknown field(s) {shown} for {name}")));
    }
    let mut argv = Argv {
        shown: name.split('.').map(str::to_owned).collect(),
        ..Argv::default()
    };
    for arg in args {
        let arg_name = text_of(arg, "name").ok_or(None)?;
        let kind = text_of(arg, "kind").ok_or(None)?;
        let flag = match field(arg, "flag") {
            Some(Value::String(f)) => Some(f.as_str()),
            Some(Value::Null) | None => None,
            Some(_) => return Err(None),
        };
        let required = field(arg, "required") == Some(&Value::Bool(true));
        let many = field(arg, "many") == Some(&Value::Bool(true));
        let value = values.get(arg_name);
        let owner_number = matches!(
            (name, arg_name),
            ("indie.goal", "monthly") | ("indie.income", "amount") | ("indie.measure", "value")
        );
        // Empty text clears the stored measure command, as `--measure ""` does.
        let clears = (name, arg_name) == ("indie.bet", "measure")
            && value.and_then(Value::as_str) == Some("");
        if missing(value) && !clears && !(owner_number && matches!(value, Some(Value::Number(_)))) {
            if required {
                return Err(refused(format!("{arg_name} is required for {name}")));
            }
            continue;
        }
        let value = value.ok_or(None)?;
        if value.is_array() && !many {
            return Err(refused(format!("{arg_name} takes one value")));
        }
        let items = match value {
            Value::Array(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        let texts = items.iter().map(py_str).collect::<Vec<_>>();
        let not_text = || refused(format!("{arg_name} takes text or numbers"));
        // A process argument cannot hold a null byte.
        let no_null = |texts: &[String]| match texts.iter().any(|t| t.contains('\0')) {
            true => Err(refused(format!("{arg_name} cannot hold a null character"))),
            false => Ok(()),
        };
        // Python shlex-splits these into script arguments, flags included (#698).
        if name == "ops.run" && arg_name == "args" {
            for text in texts {
                let words = careerbrew_voice::shlex::split(&text.ok_or_else(not_text)?)
                    .map_err(|error| refused(format!("{arg_name}: {}", error.message)))?;
                no_null(&words)?;
                argv.positional.extend(words);
            }
            continue;
        }
        if let Some(Value::Array(choices)) = field(arg, "choices") {
            let choices = choices
                .iter()
                .map(|c| c.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or(None)?;
            if !choices.is_empty()
                && texts
                    .iter()
                    .any(|t| t.as_ref().is_none_or(|t| !choices.contains(t)))
            {
                let shown = list_repr(&choices);
                return Err(refused(format!("{arg_name} must be one of {shown}")));
            }
        }
        if kind == "int" || kind == "number" {
            let whole = kind == "int";
            if !items.iter().all(|item| number_check(item, whole)) {
                let what = if whole { "whole number" } else { "number" };
                return Err(refused(format!("{arg_name} must be a {what}")));
            }
        }
        if kind == "flag" {
            if value != &Value::Bool(true) {
                return Err(refused(format!("{arg_name} is on or off")));
            }
            argv.shown.push(flag.ok_or(None)?.to_owned());
            continue;
        }
        let texts = texts
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(not_text)?;
        match flag {
            Some(flag) => {
                no_null(&texts)?;
                argv.shown
                    .extend(texts.iter().map(|t| format!("{flag}={t}")));
            }
            None => {
                if texts.iter().any(|t| t.starts_with('-')) {
                    return Err(refused(format!("{arg_name} cannot start with '-'")));
                }
                no_null(&texts)?;
                argv.positional.extend(texts);
            }
        }
    }
    Ok(argv)
}

/// The native binary: `CAREERBREW_NATIVE_BIN`, else `careerbrew-native`
/// next to this binary (both are built into one target folder).
pub(crate) fn native_bin() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CAREERBREW_NATIVE_BIN").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let here = std::env::current_exe().ok()?;
    let path = here.parent()?.join("careerbrew-native");
    path.is_file().then_some(path)
}

/// `server.post` for `/api/actions/<name>`; None forwards.
pub fn post(path: &str, body: &Value) -> Option<Answer> {
    post_with(path, body, || ())
}

/// `post` for a server: `before_proof` runs only before an owner action that
/// passed every check, just before the stored token is read.
pub(crate) fn post_with(path: &str, body: &Value, before_proof: impl FnOnce()) -> Option<Answer> {
    let body = body.as_object()?;
    let name = crate::acts::unquote(path.strip_prefix("/api/actions/")?)?;
    let values = match body.get("values") {
        v if !truthy(v) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return refused("send {values: {...}, confirm: true|false}".into()),
        None => Map::new(),
    };
    // Only the Boolean confirms: the text "false" is no yes (#1793).
    let confirm = body.get("confirm") == Some(&Value::Bool(true));
    let registry: Value = serde_json::from_str(REGISTRY).ok()?;
    let rows = field(&registry, "rows")?.as_array()?;
    let Some(action) = rows
        .iter()
        .find(|r| text_of(r, "name") == Some(name.as_str()))
    else {
        return refused(format!("unknown action {name} (see `careerbrew actions`)"));
    };
    if field(action, "route").is_some() {
        return None; // Python runs the registered web handler.
    }
    match field(action, "terminal_only") {
        Some(Value::String(reason)) => {
            return refused(format!("{name} runs in a terminal only: {reason}"));
        }
        Some(Value::Null) | None => {}
        Some(_) => return None,
    }
    match field(action, "confirm") {
        Some(Value::String(what)) if !confirm => {
            return refused(format!("{name} {what}: confirm to run it"));
        }
        Some(Value::String(_)) | Some(Value::Null) | None => {}
        Some(_) => return None,
    }
    let mut argv = match argv_for(action, &name, &values) {
        Ok(argv) => argv,
        Err(answer) => return answer,
    };
    let yes_from_confirm = field(&registry, "notes")
        .and_then(|n| field(n, "yes_from_confirm"))
        .and_then(Value::as_array)?
        .iter()
        .any(|n| n.as_str() == Some(name.as_str()));
    if yes_from_confirm {
        argv.shown.push("--yes".into());
    }
    if !argv.positional.is_empty() {
        argv.shown.push("--".into());
        argv.shown.append(&mut argv.positional);
    }
    if !native_launch(&name) {
        return None;
    }
    if !OWNER_FREE.contains(&name.as_str()) {
        before_proof();
    }
    run_native(&name, argv.shown)
}

/// The answer when `careerbrew-native` cannot be started: nothing ran.
pub const NO_PROGRAM: &str =
    "The careerbrew program beside the web server cannot start, so reinstall careerbrew.";

/// The answer when a started action ends by a signal: it may have written.
pub const STOPPED: &str =
    "The action stopped before it finished, so check what it changed before you run it again.";

/// The CLI sends only these fixed labels. Never display arbitrary child stderr.
#[derive(Clone, Copy)]
pub struct DayStage(&'static str);

macro_rules! day_stages {
    ($($name:ident),+) => {
        impl DayStage {
            $(pub const $name: Self = Self(stringify!($name));)+
            pub fn label(self) -> &'static str { self.0 }
            const ALL: &[Self] = &[$(Self::$name),+];
        }
    };
}

day_stages! {
    FOLDER, FILE_METADATA, SETTINGS_LINK, STORE, DAY_LINK, DATA_FOLDER,
    RECENT_DAYS, MACHINE, RECORDS, PLUGINS, PROJECTS, CLOCK, SETTINGS,
    TEAM_SETTINGS, DAY_RECORD, HISTORY, SIGN_IN, PLUGIN_CHECKS, WRAP,
    LOCK_PATH, LOCKED_SNAPSHOT, GATE, STATUS, PLANNER_INPUTS, PLANNER_FOLDER, TASK_PLAN,
    SAVED_PLAN, PLANNER_SETTINGS, PLAN, PLAN_INPUTS
}

fn day_refusal(name: &str, stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let next = "Try again. If it stops again, run `careerbrew checkup`.";
    for line in text.lines() {
        if let Some(row) = line.strip_prefix("refused: - ") {
            if !text.contains("possible causes") && crate::refusal::named(name, row) == Some(row) {
                return format!("{row} {next}");
            }
        }
        if let Some(label) = line.strip_prefix("day read: ") {
            if let Some(stage) = DayStage::ALL.iter().find(|s| s.0 == label) {
                let check = stage.0.to_ascii_lowercase().replace('_', " ");
                return format!("{name} stopped at the {check} check. {next}");
            }
        }
    }
    format!("{name} refused this input. {next}")
}

/// Run the action in the native binary and answer as `actions.run`.
fn run_native(name: &str, argv: Vec<String>) -> Option<Answer> {
    let Some(bin) = native_bin() else {
        return Some(Err((500, NO_PROGRAM.into())));
    };
    let context = careerbrew_vault::transfer::Context::from_env().ok();
    let token = context
        .as_ref()
        .and_then(crate::token::stored_token)
        .map(|(token, _)| token);
    // With no stored token the binary has no proof of the owner here; Python
    // runs the action. Nothing was written yet.
    if token.is_none() && !OWNER_FREE.contains(&name) {
        if matches!(name, "day.check" | "day.plan") {
            return Some(Err((
                502,
                "Could not read the web sign-in proof. Reopen the app and try again.".into(),
            )));
        }
        return None;
    }
    let mut command = Command::new(bin);
    command
        .args(&argv)
        .env("CAREERBREW_NATIVE_VIA", "ui")
        .env("CAREERBREW_NATIVE_STDOUT_TTY", "0")
        .env_remove("CAREERBREW_OWNER_PROOF")
        // A `serve` started by the console still holds its hand-over setting.
        .env_remove("CAREERBREW_NATIVE_HANDOFF")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if token.is_some() {
        command
            .env("CAREERBREW_OWNER_PROOF", "stdin")
            .stdin(Stdio::piped());
    }
    let ran = command.spawn().and_then(|mut child| {
        if let (Some(mut pipe), Some(token)) = (child.stdin.take(), token) {
            // A child that ended early closed the pipe: its exit code says why.
            let _ = writeln!(pipe, "{token}");
        }
        child.wait_with_output()
    });
    let Ok(done) = ran else {
        return Some(Err((500, NO_PROGRAM.into())));
    };
    // The child ran the action unless it says it cannot: from here on the
    // request must not run a second time.
    if done.status.code() != Some(UNSUPPORTED) {
        careerbrew_vault::write_mark::mark();
    }
    let Some(code) = done.status.code() else {
        return Some(Err((500, STOPPED.into())));
    };
    if code == UNSUPPORTED {
        if name == "day.plan" {
            let text = String::from_utf8_lossy(&done.stderr);
            if let Some(date) = crate::refusal::named(name, "requested day is not a valid date") {
                if !text.contains("possible causes")
                    && text
                        .lines()
                        .any(|line| line.strip_prefix("refused: - ") == Some(date))
                {
                    return refused(date.to_owned());
                }
            }
        }
        if matches!(name, "day.check" | "day.plan") {
            return Some(Err((502, day_refusal(name, &done.stderr))));
        }
        return None;
    }
    let mut output = String::from_utf8_lossy(&done.stdout).into_owned();
    output.push_str(&String::from_utf8_lossy(&done.stderr));
    let mut shown = Vec::new();
    if code == 0 {
        shown.push(json::s("careerbrew"));
        if name == "data.set" {
            shown.extend(["data", "set", "[arguments redacted]"].map(json::s));
        } else {
            shown.extend(argv.into_iter().map(json::s));
        }
        output = display_output(output);
    } else {
        // Check the complete answer before any cut. Never log the child's text.
        let safe = context
            .and_then(|ctx| careerbrew_setup::redaction::terms_for_print(&ctx.root).ok())
            .map(|terms| careerbrew_policy::outputs::redact_union(&output, &terms))
            .unwrap_or_default();
        // A setting or profile value can itself look like an instruction.
        let safe = match (name, argv.last()) {
            ("config.set" | "data.set", Some(value)) if !value.is_empty() => {
                safe.replace(&format!("'{value}'"), "[value]")
            }
            _ => safe,
        };
        output = failure_output(name, code, &safe);
        if let Some(answer) = action_refusal(code, done.stdout.is_empty(), &output) {
            return Some(answer);
        }
    }
    Some(Ok(json::obj(vec![
        ("action", json::s(name)),
        ("argv", J::List(shown)),
        ("exit", J::Int(i64::from(code))),
        ("output", json::s(output)),
    ])))
}

fn action_refusal(code: i32, stderr_only: bool, output: &str) -> Option<Answer> {
    if code == 1 && stderr_only && output.trim_end().ends_with("). Nothing was changed.") {
        return refused(output.trim_end().to_owned());
    }
    None
}

// A check can fail and still return the requested report. Keep fractions in
// check counts and remove paths and addresses from the surrounding text.
fn hide_locations(text: &str) -> String {
    static LOCATION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"[^\s`"'(),;]*[/\\@][^\s`"'(),;]+"#).unwrap()
    });
    LOCATION
        .replace_all(text, |matched: &regex::Captures<'_>| {
            let word = &matched[0];
            if word.split_once('/').is_some_and(|(n, d)| {
                !n.is_empty() && n.bytes().chain(d.bytes()).all(|b| b.is_ascii_digit())
            }) {
                word.to_owned()
            } else {
                "[path]".to_owned()
            }
        })
        .into_owned()
}

fn failure_output(name: &str, code: i32, output: &str) -> String {
    // A missing installation still reports the daily scan to Job search. Drop
    // the sibling fields, which include local paths.
    if name == "ops.status" {
        if let Ok(Value::Object(mut status)) = serde_json::from_str::<Value>(output) {
            if status.get("daily_scan").is_some_and(Value::is_object) {
                status.remove("home");
                status.remove("data_root");
                return Value::Object(status).to_string();
            }
        }
    }
    // These commands also have fixed, actionable answers without an error prefix.
    if (name == "backup.verify" && output == "no backup found (run `careerbrew backup create`)\n")
        || (name == "connect" && output == "Outlook sign-in waits for you to type a code: run `careerbrew connect outlook` in your terminal\n")
    {
        return format!("error: {output}");
    }
    if name == "backup.verify" && output.starts_with("error: backup file not found: ") {
        return "error: backup file not found. Check the backup name and try again.".into();
    }
    // argparse prints usage before the reason. Keep the conflicting option names.
    if let Some((_, conflict)) = output.rsplit_once("error: argument ") {
        if let Some((second, first)) = conflict.trim().split_once(": not allowed with argument ") {
            let flag = |s: &str| {
                s.starts_with("--") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            };
            if flag(first) && flag(second) {
                return format!(
                    "error: {second} and {first} cannot be combined. Choose one option."
                );
            }
        }
    }
    let line = output.trim_end();
    let lower = line.to_ascii_lowercase();
    let diagnostic = ["traceback", "usage:", "panicked", "exception:"]
        .iter()
        .any(|s| lower.contains(s));
    if !diagnostic
        && line
            .strip_prefix("error: ")
            .is_some_and(|message| !message.is_empty() && !message.chars().any(char::is_control))
    {
        return hide_locations(output);
    }
    if code == 1
        && !line.is_empty()
        && !diagnostic
        && matches!(
            name,
            "checkup"
                | "machine.ready"
                | "work.live.cycle"
                | "work.feed.cycle"
                | "work.feed.pull"
                | "work.collect"
                | "exercises.check"
                | "plugin.verify"
                | "cards.public-check"
                | "privacy.scan"
                | "day.check"
                | "prep.check"
                | "approvals.show"
                | "ops.status"
                | "learn.replay.check"
        )
    {
        return display_output(hide_locations(output));
    }
    let next = match name {
        "config.set" => "Check the settings before trying again.",
        "backup.verify" => "Check the backup name and try again.",
        "ops.run" => "Run `careerbrew ops coverage` and check the script name.",
        "work.task" if output.contains("due must be a date like") => {
            "The value for due must be a date like 2026-10-21. Correct it and try again."
        }
        "work.project.activate" | "work.project.deactivate" => {
            "Check the project status before trying again."
        }
        "work.project.list" => "Check the options and try again.",
        _ => "Check what changed before trying again.",
    };
    format!("error: {} failed. {next}", name.replace('.', " "))
}

fn display_output(output: String) -> String {
    let count = output.chars().count();
    if count <= OUTPUT_KEEP {
        return output;
    }
    let half = OUTPUT_KEEP / 2;
    let omitted = count - OUTPUT_KEEP;
    let unit = if omitted == 1 {
        "character"
    } else {
        "characters"
    };
    let head: String = output.chars().take(half).collect();
    let tail: String = output.chars().skip(count - half).collect();
    format!("{head}\n… {omitted} {unit} omitted …\n{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_failed_check_keeps_its_report_and_a_refusal_keeps_its_status() {
        let report =
            "pass  files\nFAIL  settings  -> restore /sample/local.yaml\ncheckup: 1/2 passed\n";
        let shown = failure_output("checkup", 1, report);
        assert_eq!(
            shown,
            "pass  files\nFAIL  settings  -> restore [path]\ncheckup: 1/2 passed\n"
        );
        for reason in [
            "the title is empty",
            "hours must be a number from 0.05 to 200",
        ] {
            let line = format!("error: {reason}\n");
            assert_eq!(failure_output("work.task", 2, &line), line);
        }
        let damage = "error: day/feed.ics, line 2: invalid calendar (fix: restore it from a backup). Nothing was changed.\n";
        let answer = failure_output("day.start", 1, damage);
        assert!(
            matches!(action_refusal(1, true, &answer), Some(Err((400, reason)))
            if reason.contains("invalid calendar") && !reason.contains("day/feed.ics"))
        );
    }

    #[test]
    fn failed_output_keeps_only_safe_repairs() {
        // Intentional difference from Python (#3275). No failed command transcript.
        let repair = "error: Invalid choice. Check the settings and try again.\n";
        assert_eq!(failure_output("config.set", 2, repair), repair);
        for raw in [
            "",
            "2",
            "Traceback (most recent call last)",
            "error: ",
            "error: Retry.\nprivate marker",
            "error: Traceback: retry",
        ] {
            assert_eq!(
                failure_output("config.set", 2, raw),
                "error: config set failed. Check the settings before trying again."
            );
        }
        let status =
            r#"{"home":"/sample/input","daily_scan":{"ok_days":1,"failed_days":0,"last":null}}"#;
        assert_eq!(
            serde_json::from_str::<Value>(&failure_output("ops.status", 1, status)).unwrap(),
            json!({"daily_scan":{"ok_days":1,"failed_days":0,"last":null}})
        );
    }

    #[test]
    fn long_action_output_marks_the_gap_and_keeps_both_ends() {
        let head = "α".repeat(10_000);
        let tail = "🔚".repeat(10_000);
        let exact = format!("{head}{tail}");
        assert_eq!(display_output(exact.clone()), exact);
        assert_eq!(
            display_output(format!("{head}abc{tail}")),
            format!("{head}\n… 3 characters omitted …\n{tail}")
        );
    }

    /// Script flags pass through `ops.run`, and one string splits (#698).
    #[test]
    fn ops_run_passes_script_flags_through() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let rows = registry["rows"].as_array().unwrap();
        let row = rows.iter().find(|row| row["name"] == "ops.run").unwrap();
        let values =
            serde_json::from_str(r#"{"script": "scan", "args": ["--dry-run", "--limit 5"]}"#)
                .unwrap();
        let argv = argv_for(row, "ops.run", &values).unwrap_or_else(|_| panic!("refused"));
        assert_eq!(argv.positional, ["scan", "--dry-run", "--limit", "5"]);
    }

    #[test]
    fn number_texts_follow_python() {
        for ok in ["1", "+2", "-30"] {
            assert!(int_text(ok), "{ok}");
        }
        for bad in ["", "1.0", "x", "0x1", "+"] {
            assert!(!int_text(bad), "{bad}");
        }
        for ok in ["1", "1.", ".5", "1e5", "-1.5E-3", "inf", "-Infinity", "NaN"] {
            assert!(float_text(ok), "{ok}");
        }
        for bad in ["", ".", "e5", "1e", "x", "1.2.3", "infx"] {
            assert!(!float_text(bad), "{bad}");
        }
        assert!(undecided(" 1") && undecided("1_0") && !undecided("12"));
    }

    #[test]
    fn missing_and_truthy_follow_python() {
        let v = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        for m in ["null", "false", "\"\"", "[]", "0", "0.0"] {
            assert!(missing(Some(&v(m))), "{m}");
        }
        for m in ["true", "\"a\"", "[0]", "1", "{}"] {
            assert!(!missing(Some(&v(m))), "{m}");
        }
        assert!(!truthy(Some(&v("{}"))) && truthy(Some(&v("{\"a\":1}"))));
    }

    #[test]
    fn empty_forms_build_only_the_registered_command_words() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let mut checked = 0;
        for row in registry["rows"].as_array().unwrap() {
            if row["ui"] != true
                || !row["confirm"].is_null()
                || row.get("route").is_some()
                || row["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|arg| arg["required"] == true)
            {
                continue;
            }
            let name = row["name"].as_str().unwrap();
            let argv = argv_for(row, name, &Map::new()).unwrap_or_else(|_| panic!("{name}"));
            assert_eq!(argv.shown, name.split('.').collect::<Vec<_>>(), "{name}");
            assert!(argv.positional.is_empty(), "{name}");
            checked += 1;
        }
        assert!(checked >= 116, "only {checked} empty forms");
    }

    #[test]
    fn the_route_file_and_the_rollback_switch_pick_the_program() {
        let set = |key: &'static str, value: &'static str| {
            move |asked: &str| (asked == key).then(|| value.to_owned())
        };
        for name in [
            "work.task-set",
            "day.start",
            "checkup",
            "ops.run",
            "ops.install",
        ] {
            assert!(launch_with(name, |_| None), "{name}");
        }
        let off = set("CAREERBREW_ROUTE_WORK_TASK_SET", " Python ");
        assert!(!launch_with("work.task-set", off));
        let other = set("CAREERBREW_ROUTE_WORK_TASK_SET", "yes");
        assert!(launch_with("work.task-set", other));
        // A name the route file does not hold runs only when the switch says so.
        let added = set("CAREERBREW_ROUTE_JOBS_SYNTHETIC", "native");
        assert!(launch_with("jobs.synthetic", added));
        assert!(!launch_with("jobs.synthetic", |_| None));
    }

    /// The expected argv is what Python's `argv_for` builds for these values.
    #[test]
    fn unusual_values_reach_the_native_reader_as_python_writes_them() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let built = |name: &str, values: Value| {
            let row = registry["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["name"] == name)
                .unwrap();
            argv_for(row, name, values.as_object().unwrap()).map(|a| {
                let mut argv = a.shown;
                if !a.positional.is_empty() {
                    argv.push("--".into());
                    argv.extend(a.positional);
                }
                argv
            })
        };
        for (name, values, argv) in [
            (
                "day.send",
                json!({"text": "- shipped"}),
                &["day", "send", "--text=- shipped"][..],
            ),
            (
                "interview",
                json!({"company": "acme", "level": " \u{0663}_0 "}),
                &["interview", "--level= \u{0663}_0 ", "--", "acme"],
            ),
            (
                "config.set",
                json!({"key": "a", "value": 1.5}),
                &["config", "set", "--", "a", "1.5"],
            ),
            (
                "config.set",
                json!({"key": "a", "value": true}),
                &["config", "set", "--", "a", "True"],
            ),
            (
                "ops.run",
                json!({"script": "scan", "args": "--dry-run 'two words'"}),
                &["ops", "run", "--", "scan", "--dry-run", "two words"],
            ),
            (
                "ops.run",
                json!({"script": "liveness", "args": "--file u.txt"}),
                &["ops", "run", "--", "liveness", "--file", "u.txt"],
            ),
        ] {
            let got = built(name, values).unwrap_or_else(|_| panic!("{name}"));
            assert_eq!(got, argv, "{name}");
        }
        for (name, values, message) in [
            (
                "config.show",
                json!({"it's": 1}),
                "unknown field(s) [\"it's\"] for config.show",
            ),
            (
                "config.set",
                json!({"key": "a", "value": {"b": 1}}),
                "value takes text or numbers",
            ),
            (
                "config.set",
                json!({"key": "a", "value": "b\u{0}"}),
                "value cannot hold a null character",
            ),
            (
                "interview",
                json!({"company": "acme", "level": "1__0"}),
                "level must be a whole number",
            ),
            (
                "ops.run",
                json!({"script": "scan", "args": "'open"}),
                "args: No closing quotation",
            ),
            // Only the pass-through argument takes flags.
            (
                "ops.run",
                json!({"script": "--help"}),
                "script cannot start with '-'",
            ),
        ] {
            assert_eq!(
                built(name, values).err(),
                Some(Some(Err((400, message.to_owned())))),
                "{name}"
            );
        }
    }

    #[test]
    fn every_owner_free_action_is_a_unique_native_web_command() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let rows = registry["rows"].as_array().unwrap();
        let names: std::collections::BTreeSet<_> = OWNER_FREE.iter().copied().collect();
        assert!(!names.is_empty());
        assert_eq!(names.len(), OWNER_FREE.len(), "duplicate native action");
        for name in names {
            let row = rows
                .iter()
                .find(|row| row["name"] == name)
                .unwrap_or_else(|| panic!("{name} is missing from the registry"));
            assert!(row["terminal_only"].is_null(), "{name} is terminal only");
            assert!(field(row, "route").is_none(), "{name} is a web handler");
            assert!(launch_with(name, |_| None), "{name} must default to native");
        }
    }
}

#[cfg(test)]
mod dispatch_contract {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_terminal_and_confirmation_guards_precede_execution() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let (mut terminal, mut confirm) = (0, 0);
        for row in registry["rows"].as_array().unwrap() {
            let name = row["name"].as_str().unwrap();
            let path = format!("/api/actions/{name}");
            if let Some(reason) = row["terminal_only"].as_str() {
                terminal += 1;
                let message = format!("{name} runs in a terminal only: {reason}");
                for consent in [false, true] {
                    assert_eq!(
                        post(&path, &json!({"confirm":consent})),
                        Some(Err((400, message.clone())))
                    );
                }
            } else if let Some(reason) = row["confirm"].as_str() {
                confirm += 1;
                let message = format!("{name} {reason}: confirm to run it");
                assert_eq!(post(&path, &json!({})), Some(Err((400, message))));
            }
        }
        assert!(
            terminal >= 20 && confirm >= 33,
            "{terminal} terminal, {confirm} confirmation"
        );
    }

    #[test]
    fn the_privacy_scan_action_takes_two_drafts() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let action = registry["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "privacy.scan")
            .unwrap();
        let values = json!({"files": ["draft.title", "draft.md"]});
        let argv = argv_for(action, "privacy.scan", values.as_object().unwrap())
            .unwrap_or_else(|_| panic!("two files are refused"));
        assert_eq!(
            argv.shown,
            ["privacy", "scan", "--file=draft.title", "--file=draft.md"]
        );
        assert!(argv.positional.is_empty());
    }

    #[test]
    fn request_fields_are_checked_before_an_action_runs() {
        let refusals = [
            ("config.set", json!({}), "key is required for config.set"),
            (
                "config.set",
                json!({"key": "--purge-data", "value": "1"}),
                "key cannot start with '-'",
            ),
            (
                "config.show",
                json!({"nope": 1}),
                "unknown field(s) ['nope'] for config.show",
            ),
            (
                "machine.set",
                json!({"role": "boss"}),
                "role must be one of ['personal', 'corporate']",
            ),
            (
                "plugin.add",
                json!({"source": ["a", "b"]}),
                "source takes one value",
            ),
            ("day.log", json!({"show": "yes"}), "show is on or off"),
            (
                "interview",
                json!({"company": "acme", "level": "3;x"}),
                "level must be a whole number",
            ),
        ];
        for (name, values, message) in refusals {
            assert_eq!(
                post(
                    &format!("/api/actions/{name}"),
                    &json!({"values": values, "confirm": true})
                ),
                Some(Err((400, message.to_owned()))),
                "{name}"
            );
        }
    }

    #[test]
    fn action_cases_exercise_live_fields() {
        let registry: Value = serde_json::from_str(REGISTRY).unwrap();
        let fixture: Value = serde_json::from_str(crate::cases::FIXTURE).unwrap();
        let mut integers = std::collections::BTreeSet::new();
        for case in fixture["cases"].as_array().unwrap() {
            let Some(path) = case["path"].as_str().unwrap().strip_prefix("/api/actions/") else {
                continue;
            };
            let id = case["id"].as_str().unwrap();
            if id == "actions-run-unknown" {
                continue;
            }
            let name = path.split('?').next().unwrap();
            let row = registry["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["name"] == name)
                .unwrap_or_else(|| panic!("unknown action for {id}"));
            if matches!(id, "actions-run-not-whole" | "actions-run-float-not-whole") {
                let body: Value = serde_json::from_str(case["body"].as_str().unwrap()).unwrap();
                for field in body["values"].as_object().unwrap().keys() {
                    assert!(
                        row["args"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|arg| arg["name"] == field.as_str() && arg["kind"] == "int"),
                        "{id} {field}"
                    );
                    integers.insert(id);
                }
            }
        }
        assert_eq!(integers.len(), 2);
    }
}
