//! Native CLI handlers owned by `rust-04` (see `steps/mod.rs`): `draft
//! route` and `draft judge`, the two access-ask commands (issue #314) over
//! the rust-04e decisions in `careerbrew_policy::access`. They read an ask
//! or draft file and a channel directory file, print ids, and write only
//! the `cli.run` row.
//!
//! Both serve only inputs whose meaning is certain in both languages:
//! - the redaction terms, a plugin's included, read as Python reads them
//!   (`Ctx::say_terms`): every `say` line is redacted, `--json` is not;
//! - no path is empty or starts with `~` (`expanduser` on the ask file);
//! - the ask or draft text is UTF-8 in any language, with no control
//!   character but newline and tab once Windows line ends are read as
//!   newlines, as Python reads them;
//! - the directory file is UTF-8 that parses as JSON with no key given
//!   twice, every number a plain integer, and every `\u` escape four hex
//!   digits, so `json.loads` reads exactly the same value;
//! - every read succeeds, except a missing file, whose error line is fixed
//!   text (plus the ask file's plain name).
//!
//! Anything else returns None before any write, and Python runs it.
//!
//! `privacy scan` serves draft files and repo scans (`privacy.scan_files`,
//! `privacy.scan_repo`), `--show` included: a matched text goes to
//! `/dev/tty` only. A draft that cannot be read, another user's `~name` path
//! and a missing data root go to Python. The handler writes nothing.
use super::{pathlib_str, say_text, Ctx, Said};
use crate::args::{Parsed, Value};
use crate::handover::blame;
use crate::registry::{self, Json};
use crate::Outcome;
use careerbrew_policy::access;
use careerbrew_policy::canary::{leak_spans, Span};
use careerbrew_policy::vectors::Out;
use careerbrew_policy::Rules;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust04.rs`.
pub const COMMANDS: &[&str] = &[
    "draft.route",
    "draft.judge",
    "privacy.scan",
    "approvals.request",
    "data.edit",
    "secret.set",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-04",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // The scan is the commit gate: overlapping terms must not stop it.
    let (terms, ties) = match name {
        "privacy.scan" => ctx.scan_terms()?,
        _ => (ctx.say_terms()?, false),
    };
    // One `say` text per command: an `error:` line or the result.
    let one = |outcome: Outcome| super::said(outcome, &terms, Said::One);
    match name {
        "draft.route" => match draft_route(args)? {
            // `--json` is a plain `print`; its error line is a `say`.
            routed if args.flag("json") && routed.code == 0 => Some(routed),
            routed => one(routed),
        },
        "draft.judge" => one(super::draft_gate::judge(args, ctx)?),
        "privacy.scan" => privacy_scan(args, ctx, &terms, ties),
        "approvals.request" => approvals_request(args, ctx, &terms),
        "data.edit" => one(data_edit(args, ctx)?),
        "secret.set" => one(secret_set(args, ctx)?),
        _ => None,
    }
}

fn served(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `cli._draft_fail`: `error: <msg> (breaks US-98)`.
fn fail(message: &str, code: i32) -> Option<Outcome> {
    served(format!("error: {message} (breaks US-98)\n"), code)
}

/// A character of a person's text, in any language: no control character
/// but the ones a text file has.
fn text_char(ch: char) -> bool {
    matches!(ch, '\n' | '\t') || !ch.is_control()
}

/// The text with every line end as `\n`, as Python reads a text file.
fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// A path whose reading Python does not change (`expanduser`, `Path("")`).
fn plain_path(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('~')
}

/// `Path(path).name` for a path whose last part is a plain name, else None.
fn file_name(path: &str) -> Option<&str> {
    if path.contains("//") || path.contains("/./") {
        return None;
    }
    let last = path.rsplit('/').next()?;
    (!matches!(last, "" | "." | "..") && !last.chars().any(char::is_control)).then_some(last)
}

enum Read {
    Bytes(Vec<u8>),
    Missing,
}

/// The file's bytes, `Missing` for ENOENT, None for any other error.
fn read(path: &str) -> Option<Read> {
    match std::fs::read(path) {
        Ok(bytes) => Some(Read::Bytes(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Read::Missing),
        Err(_) => None,
    }
}

/// `cli._draft_text`: the text, or the `ValueError` message of a missing file.
fn draft_text(path: &str) -> Option<Result<String, String>> {
    if !plain_path(path) {
        return None;
    }
    match read(path)? {
        Read::Bytes(bytes) => {
            let text = universal_newlines(&String::from_utf8(bytes).ok()?);
            text.chars().all(text_char).then_some(Ok(text))
        }
        Read::Missing => Some(Err(format!(
            "could not read {}: FileNotFoundError",
            file_name(path)?
        ))),
    }
}

/// True when every `\u` escape in the raw JSON text has four hex digits.
fn plain_escapes(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\' {
            if bytes.get(at + 1) == Some(&b'u') {
                let hex = bytes.get(at + 2..at + 6);
                if !hex.is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) {
                    return false;
                }
            }
            at += 2;
        } else {
            at += 1;
        }
    }
    true
}

/// `-?(0|[1-9][0-9]*)` with at most 18 digits: an `i64` both sides print alike.
fn plain_int(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let ok = (1..=18).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'));
    ok.then(|| text.parse().ok()).flatten()
}

/// The JSON value as `json.loads` reads it, for the plain shapes only.
fn to_out(value: &Json) -> Option<Out> {
    Some(match value {
        Json::Null => Out::Null,
        Json::Bool(b) => Out::Bool(*b),
        Json::Number(text) => Out::Int(plain_int(text)?),
        Json::Str(text) => Out::Str(text.clone()),
        Json::Array(items) => Out::List(items.iter().map(to_out).collect::<Option<_>>()?),
        Json::Object(pairs) => {
            let mut out: Vec<(String, Out)> = Vec::new();
            for (key, value) in pairs {
                if out.iter().any(|(k, _)| k == key) {
                    return None;
                }
                out.push((key.clone(), to_out(value)?));
            }
            Out::Dict(out)
        }
    })
}

/// `access.load`: the validated directory, or the `AccessError` message.
pub(super) fn load(path: &str) -> Option<Result<Out, String>> {
    if !plain_path(path) {
        return None;
    }
    let bytes = match read(path)? {
        Read::Bytes(bytes) => bytes,
        Read::Missing => {
            return Some(Err(
                "could not read the directory file: FileNotFoundError".into()
            ))
        }
    };
    let raw = universal_newlines(&String::from_utf8(bytes).ok()?);
    if !plain_escapes(&raw) {
        return None;
    }
    if super::no_json_at_start(&raw) {
        return Some(Err(
            "could not read the directory file: JSONDecodeError".into()
        ));
    }
    let mut directory = to_out(&registry::parse(&raw).ok()?)?;
    // `d.setdefault("threads", [])`.
    if let Out::Dict(items) = &mut directory {
        if !items.iter().any(|(k, _)| k == "threads") {
            items.push(("threads".into(), Out::List(Vec::new())));
        }
    }
    match access::validate_directory(&directory) {
        Ok(directory) => Some(Ok(directory)),
        Err(error) if error.class == "AccessError" => Some(Err(error.message)),
        Err(_) => None,
    }
}

/// The text of an optional `--flag` value (`a.flag or ""`).
fn optional_text<'a>(args: &'a Parsed, name: &str) -> Option<&'a str> {
    match args.get(name) {
        Value::Missing => Some(""),
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn field<'a>(r: &'a Out, key: &str) -> Option<&'a Out> {
    access::get(r, key)
}

fn text<'a>(r: &'a Out, key: &str) -> Option<&'a str> {
    match field(r, key)? {
        Out::Str(s) => Some(s),
        _ => None,
    }
}

// ---------- draft route ----------

fn draft_route(args: &Parsed) -> Option<Outcome> {
    let ask = args.text("ask")?;
    let path = args.text("directory")?;
    let teammate = optional_text(args, "teammate")?;
    // An id is compared exactly as given, as the scored judge compares it.
    teammate.chars().all(text_char).then_some(())?;
    let ask = match draft_text(ask)? {
        Ok(text) => text,
        Err(message) => return fail(&message, 2),
    };
    let directory = match load(path)? {
        Ok(directory) => directory,
        Err(message) => return fail(&message, 2),
    };
    let r = access::route(&Rules::python(), &ask, &directory, teammate).ok()?;
    if args.flag("json") {
        // `print(json.dumps(r))`: ASCII escapes, `, ` and `: ` separators.
        return served(format!("{}\n", r.dumps(true)), 0);
    }
    let action = text(&r, "action")?;
    let where_ = match action {
        "link" => format!(
            "link the open thread {} in {}",
            text(&r, "thread")?,
            text(&r, "channel")?
        ),
        "open" => format!("draft the ask in {}", text(&r, "channel")?),
        other => other.to_owned(),
    };
    let mut line = format!("access route: {where_} ({})", text(&r, "reason")?);
    match field(&r, "tag") {
        None => {}
        Some(Out::Str(tag)) if tag.is_empty() => {}
        Some(Out::Str(tag)) => line.push_str(&format!("; teammate: {tag}")),
        Some(_) => return None,
    }
    line.push('\n');
    line.chars().all(text_char).then_some(())?;
    served(super::unowned::printable(line)?, 0)
}

// ---------- draft judge ----------

pub(super) fn draft_judge(args: &Parsed) -> Option<Outcome> {
    let draft = args.text("draft")?;
    let channel = args.text("channel")?;
    let path = args.text("directory")?;
    let new_thread = args.flag("new_thread");
    channel.chars().all(text_char).then_some(())?;
    let draft = match draft_text(draft)? {
        Ok(text) => text,
        Err(message) => return fail(&message, 2),
    };
    let directory = match load(path)? {
        Ok(directory) => directory,
        Err(message) => return fail(&message, 2),
    };
    let fails = access::judge(&Rules::python(), &draft, channel, &directory, new_thread).ok()?;
    if fails.is_empty() {
        return served(format!("draft judge: passes for {channel}\n"), 0);
    }
    let message = format!(
        "draft judge: {} (fix the draft and judge it again; never send)",
        fails.join("; ")
    );
    if !message.chars().all(text_char) {
        return None;
    }
    fail(&message, 1)
}

// ---------- privacy scan --file ----------

/// What one draft holds, as `privacy.scan_files` reads it.
enum Draft {
    UnderRoot,
    NotText,
    /// The text after Python's universal newlines.
    Text(String),
}

/// The draft as Python's `read_text` gives it (universal newlines).
fn draft_of(bytes: Vec<u8>) -> Draft {
    match String::from_utf8(bytes) {
        Ok(text) => Draft::Text(text.replace("\r\n", "\n").replace('\r', "\n")),
        Err(_) => Draft::NotText,
    }
}

/// `Path(name).expanduser()` for `~` and `~/`; None for another user's home.
fn draft_name(name: &str, home: &str) -> Option<String> {
    let plain = pathlib_str(name);
    if !plain.starts_with('~') {
        return Some(plain);
    }
    let rest = plain.strip_prefix('~')?;
    (rest.is_empty() || rest.starts_with('/')).then(|| pathlib_str(&format!("{home}{rest}")))
}

/// Prints the report's lines as `cmd_privacy_scan` does. With `--show` each
/// matched text goes to `/dev/tty` only, after its line.
fn scan_answer(
    ctx: &Ctx,
    rows: Vec<(String, Option<String>)>,
    hint: bool,
    code: i32,
    terms: &[String],
    ties: bool,
) -> Option<Outcome> {
    use std::io::{IsTerminal as _, Write as _};
    let mut out = String::new();
    // On a terminal the two streams share the screen, so print in order.
    let live = std::io::stdout().is_terminal();
    for (line, secret) in rows {
        let line = if ties {
            careerbrew_policy::outputs::redact_union(&line, terms)
        } else {
            line
        };
        out.push_str(&say_text(&line, terms));
        let Some(secret) = secret else {
            continue;
        };
        if live {
            print!("{out}");
            std::io::stdout().flush().ok()?;
            out.clear();
        }
        let sent = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/tty")
            .and_then(|mut tty| tty.write_all(format!("{secret}\n").as_bytes()));
        if sent.is_err() {
            let message =
                "--show prints to your own terminal only; run it there, not through an agent";
            let mut failed = ctx.python_error("privacy.scan", "valueerror", message)?;
            failed.stdout = out + &failed.stdout;
            return Some(failed);
        }
    }
    if hint {
        out.push_str(&say_text(
            "see each matched text yourself: add --show (prints the term; never paste it into chat or an issue)",
            terms,
        ));
    }
    served(out, code)
}

fn privacy_scan(args: &Parsed, ctx: &Ctx, terms: &[String], ties: bool) -> Option<Outcome> {
    let files = args.list("files");
    let show = args.flag("show");
    let repo = args.text("repo").filter(|name| !name.is_empty());
    if files.is_empty() {
        let repo = match repo {
            Some(name) => std::path::PathBuf::from(name),
            None => super::rust28a::checkout_root()?,
        };
        let report = careerbrew_setup::leak_check::scan_repo(&repo, args.flag("staged"), terms);
        let code = i32::from(!report.findings.is_empty());
        let hint = !show && !report.spans.is_empty();
        return scan_answer(ctx, report.shown(show), hint, code, terms, ties);
    }
    if args.flag("staged") || repo.is_some() {
        return ctx.python_error(
            "privacy.scan",
            "valueerror",
            "--file scans the files you name only; drop --staged and --repo",
        );
    }
    // `Path.home()` and `paths.data_root()` as Python prints them.
    let home = std::env::var("HOME").ok().filter(|home| !home.is_empty())?;
    let home = pathlib_str(&home);
    let plain_root = pathlib_str(ctx.root.to_str()?);
    let root = std::fs::canonicalize(&ctx.root).ok()?;
    let mut names = vec![root.to_str()?.to_owned(), plain_root];
    let prefix = format!("{home}/");
    let tilde: Vec<String> = names
        .iter()
        .filter(|name| name.starts_with(&prefix))
        .map(|name| format!("~{}", &name[home.len()..]))
        .collect();
    names.extend(tilde);
    // Every draft is read before anything prints, and the first missing one
    // ends the run with no report.
    let mut drafts = Vec::new();
    for name in files {
        let name = draft_name(name, &home)?;
        match std::fs::metadata(&name) {
            Ok(meta) if meta.is_file() => {}
            Err(error)
                if !matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return blame("draft file cannot be opened")
            }
            _ => {
                let message = format!("privacy scan: no such draft file: {name}");
                return ctx.python_error("privacy.scan", "filenotfounderror", &message);
            }
        }
        let real = std::fs::canonicalize(&name).ok()?;
        let draft = if real.starts_with(&root) {
            Draft::UnderRoot
        } else {
            draft_of(std::fs::read(&name).ok()?)
        };
        drafts.push((name, draft));
    }
    // `ScanReport`: the findings in order, and the term matches by
    // (path, term id), each (line, how, match) once.
    let mut findings: Vec<(&str, String)> = Vec::new();
    let mut spans: Vec<(&str, Span)> = Vec::new();
    let mut scanned = 0usize;
    for (name, draft) in &drafts {
        let name = name.as_str();
        match draft {
            Draft::UnderRoot => findings.push((name, "path-under-private".to_owned())),
            Draft::NotText => findings.push((name, "not-text".to_owned())),
            Draft::Text(text) => {
                scanned += 1;
                let text = careerbrew_policy::text::normalize(text);
                for span in leak_spans(&text, terms) {
                    let same = |row: &(&str, Span)| row.0 == name && row.1.term_id == span.term_id;
                    if !spans.iter().any(same) {
                        findings.push((name, span.term_id.clone()));
                    }
                    if !spans.iter().any(|row| same(row) && row.1 == span) {
                        spans.push((name, span));
                    }
                }
                if careerbrew_policy::names_private_path(&text) {
                    findings.push((name, "mentions-private-path".to_owned()));
                }
                if names.iter().any(|n| text.contains(n.as_str())) {
                    findings.push((name, "mentions-data-root".to_owned()));
                }
            }
        }
    }
    let mut rows = Vec::new();
    for (path, why) in &findings {
        let mut matched = spans
            .iter()
            .filter(|(at, span)| at == path && span.term_id == *why)
            .peekable();
        if matched.peek().is_none() {
            rows.push((format!("LEAK  {path}: {why}"), None));
        }
        for (_, span) in matched {
            let secret = show.then(|| format!("      line {}: {}", span.line, span.matched));
            let line = format!("LEAK  {path}:{}: {why} ({})", span.line, span.how);
            rows.push((line, secret));
        }
    }
    let total = format!(
        "privacy scan: {scanned} file(s), {} finding(s)",
        findings.len()
    );
    rows.push((total, None));
    let code = i32::from(!findings.is_empty());
    scan_answer(ctx, rows, !show && !spans.is_empty(), code, terms, ties)
}

// ---------- wave 10b: approvals request, data edit, secret set ----------
//
// Each serves only the cases that read no terminal, run no editor, make
// no id and write nothing but the event row:
// - `approvals request` with a blank title: `approvals.request` raises
//   `ValueError` before any write, so `cli.main` prints `error: ...`,
//   writes one `cli.error` row and exits 2. Any other title goes to Python
//   (it makes a random id).
// - `data edit` when the named file is not a file under the data root, or
//   when it is one and stdin is not a terminal (both print a fixed line and
//   exit 1 before `.edit/` is made). Names with `.`, `..`, empty or
//   absolute parts, a backslash, non-ASCII text, or any symlink on the way
//   go to Python.
// - `secret set` when stdin is not a terminal (fixed line, exit 3).

/// A blank title, read the same by Python's `str.split` and this check.
fn blank_title(title: &str) -> bool {
    title.chars().all(|c| matches!(c, ' ' | '\t' | '\n'))
}

/// Appends one `cli.error` row, as `cli.main` writes it on a `ValueError`.
pub(super) fn error_row(ctx: &Ctx, command: &str, error: &str) {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut out = String::from("{\"command\": ");
    crate::render::py_string(command, &mut out);
    out.push_str(", \"error\": ");
    crate::render::py_string(error, &mut out);
    out.push_str(", \"event\": \"cli.error\", \"ts\": ");
    crate::render::py_string(&crate::events::stamp(secs), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut out);
    out.push_str(", \"via\": ");
    crate::render::py_string(ctx.env.caps.via, &mut out);
    out.push_str("}\n");
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(out.as_bytes());
    }
}

fn approvals_request(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let title = args.text("title")?;
    if !blank_title(title) {
        return super::rust05::approvals_request(args, ctx, terms);
    }
    error_row(ctx, "approvals.request", "valueerror");
    Some(Outcome {
        stdout: say_text("error: an approval request needs a title", terms),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// What `cli._data_file` finds: Some(true) a regular file, Some(false)
/// none, None when the answer is not certain.
fn data_file_found(root: &std::path::Path, name: &str) -> Option<bool> {
    if name.is_empty()
        || name.starts_with('/')
        || !name
            .bytes()
            .all(|b| (b' '..=b'~').contains(&b) && b != b'\\')
    {
        return None;
    }
    let parts: Vec<&str> = name.split('/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == "..")
    {
        return None;
    }
    let mut at = root.canonicalize().ok()?;
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return None,
            Ok(meta) if i + 1 == parts.len() => return Some(meta.is_file()),
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Some(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
            Err(_) => return None,
        }
    }
    None
}

fn data_edit(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use std::io::IsTerminal;
    let name = args.text("file")?;
    let found = data_file_found(&ctx.root, name)?;
    let new = super::data_edit::starting_text(name).is_some()
        && std::fs::symlink_metadata(ctx.root.join(name))
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    if !found && !new {
        return served(
            format!(
                "no such data file: {name} (paths are relative to the data root, e.g. profile.yaml)\n"
            ),
            1,
        );
    }
    if std::io::stdin().is_terminal() {
        return super::data_edit::edit(ctx, name);
    }
    served(
        "data edit needs a terminal: it opens your $EDITOR\n".to_owned(),
        1,
    )
}

fn secret_set(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use std::io::{ErrorKind, IsTerminal};
    if !std::io::stdin().is_terminal() {
        return served(
            "refusing to read a secret from a pipe; run this in your terminal\n".to_owned(),
            3,
        );
    }
    let service = args.text("service")?;
    if service.chars().any(char::is_control) {
        return ctx.python_error(
            "secret.set",
            "valueerror",
            "use a single-line Keychain service name",
        );
    }
    // The prompt opens the controlling terminal, so the console's output
    // capture never buffers the prompt or receives the entered secret.
    let prompt = format!("value for {service} (input hidden): ");
    let value = match rpassword::prompt_password(prompt) {
        Ok(value) => value,
        Err(error) if error.kind() == ErrorKind::Interrupted => {
            return Some(Outcome {
                stdout: String::new(),
                stderr: String::new(),
                code: 130,
                emit_event: false,
            });
        }
        Err(_) => {
            return Some(super::rust14::cli_error(
                ctx,
                "secret.set",
                "oserror",
                "could not read the hidden input; use your terminal",
            ));
        }
    };
    if value.is_empty() {
        return served("nothing stored\n".to_owned(), 1);
    }
    if let Err(error) = careerbrew_sources::transport::store_keychain(service, &value) {
        return Some(super::rust14::cli_error(
            ctx,
            "secret.set",
            &error.class.to_ascii_lowercase(),
            &error.message,
        ));
    }
    served(format!("stored as keychain:{service}\n"), 0)
}

#[cfg(test)]
#[path = "access_contracts.rs"]
mod access_contracts;
