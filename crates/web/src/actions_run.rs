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

// Only fixed stage names and source line numbers may leave the child.
// Never forward arbitrary stderr from an unsupported command.
fn day_refusal(name: &str, stderr: &[u8]) -> String {
    const READS: &[&str] = &[
        "calendar error",
        "calendar errors",
        "checked count",
        "checks",
        "clock",
        "data folder",
        "day link",
        "day record",
        "empty plan",
        "end time",
        "failure limit",
        "failure list",
        "file metadata",
        "folder",
        "folder entry",
        "free time",
        "gate",
        "history",
        "input folder",
        "input link",
        "lock path",
        "locked snapshot",
        "machine",
        "meetings",
        "page",
        "page clock",
        "page folder",
        "page terms",
        "plan",
        "plan comparison",
        "plan input",
        "plan inputs",
        "plan lock",
        "plan path",
        "planner folder",
        "planner inputs",
        "planner settings",
        "plugin checks",
        "plugins",
        "prior date",
        "projects",
        "reason",
        "recent days",
        "records",
        "relative path",
        "retry limit",
        "retry list",
        "saved plan",
        "schedule",
        "settings",
        "settings aliases",
        "settings link",
        "sign in",
        "start time",
        "status",
        "step declarations",
        "step duration",
        "step gate",
        "step name",
        "step names",
        "step order",
        "step settings",
        "step timeout",
        "store",
        "task",
        "task plan",
        "team settings",
        "title",
        "unplaced tasks",
        "vault",
        "work days",
        "wrap",
        "wrap command",
        "wrap end",
        "wrap hold",
        "wrap phase",
        "wrap time",
    ];
    let error = String::from_utf8_lossy(stderr);
    for line in error.lines() {
        if let Some((stage, number)) = line
            .strip_prefix("day read: ")
            .and_then(|s| s.split_once(':'))
        {
            if let (Some(stage), Ok(number)) =
                (READS.iter().find(|&&s| s == stage), number.parse::<u32>())
            {
                return format!("{name} stopped at the {stage} check (line {number}).");
            }
        }
        if let Some(text) = line.strip_prefix("refused: - ") {
            if let Some(sentence) = crate::refusal::named(name, text).filter(|&s| s == text) {
                if !error.contains("possible causes") {
                    return sentence.to_owned();
                }
            }
        }
    }
    format!("{name} refused this input before the action could run (exit 64).")
}

// A concurrent atomic save replaces the inode. Re-read only the proof,
// before starting any process. A stable refusal stays a refusal.
fn read_proof<T>(path: &std::path::Path, mut read: impl FnMut() -> Option<T>) -> Option<T> {
    use std::os::unix::fs::MetadataExt;
    let identity = || std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
    let before = identity();
    let result = read();
    if before != identity() {
        read()
    } else {
        result
    }
}

/// Run the action in the native binary and answer as `actions.run`.
fn run_native(name: &str, argv: Vec<String>) -> Option<Answer> {
    let Some(bin) = native_bin() else {
        return Some(Err((500, NO_PROGRAM.into())));
    };
    let day_action = matches!(name, "day.check" | "day.plan");
    let token = careerbrew_vault::transfer::Context::from_env()
        .ok()
        .and_then(|vault| {
            let read = || crate::token::stored_token(&vault);
            if day_action {
                read_proof(&crate::token::web_token_path(&vault.root), read)
            } else {
                read()
            }
        })
        .map(|(token, _)| token);
    // With no stored token the binary has no proof of the owner here; Python
    // runs the action. Nothing was written yet.
    if token.is_none() && !OWNER_FREE.contains(&name) {
        if day_action {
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
        if day_action {
            return Some(Err((502, day_refusal(name, &done.stderr))));
        }
        return None;
    }
    if code == 1 && done.stdout.is_empty() {
        let error = String::from_utf8_lossy(&done.stderr);
        if error.starts_with("error: ")
            && error.lines().count() == 1
            && error.ends_with("). Nothing was changed.\n")
        {
            return refused(error.trim_end().to_owned());
        }
    }
    let mut output = String::from_utf8_lossy(&done.stdout).into_owned();
    output.push_str(&String::from_utf8_lossy(&done.stderr));
    let output = display_output(output);
    let mut shown = vec![json::s("careerbrew")];
    if name == "data.set" {
        shown.extend(["data", "set", "[arguments redacted]"].map(json::s));
    } else {
        shown.extend(argv.into_iter().map(json::s));
    }
    Some(Ok(json::obj(vec![
        ("action", json::s(name)),
        ("argv", J::List(shown)),
        ("exit", J::Int(i64::from(code))),
        ("output", json::s(output)),
    ])))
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
    fn only_a_replaced_proof_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record");
        let next = dir.path().join("next");
        std::fs::write(&path, "first").unwrap();
        std::fs::write(&next, "second").unwrap();
        let mut reads = 0;
        let got = read_proof(&path, || {
            reads += 1;
            let value = std::fs::read_to_string(&path).ok();
            if reads == 1 {
                std::fs::rename(&next, &path).unwrap();
            }
            value
        });
        assert_eq!(reads, 2);
        assert_eq!(got.as_deref(), Some("second"));
        assert!(read_proof(&path, || {
            reads += 1;
            None::<String>
        })
        .is_none());
        assert_eq!(reads, 3);
        assert!(
            !day_refusal("day.check", b"day read: synthetic private value:123")
                .contains("synthetic")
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
