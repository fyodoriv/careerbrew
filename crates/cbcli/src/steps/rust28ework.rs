//! Native CLI handlers owned by `rust-28e` (issue #390), work group: the
//! certain error cases of `work project import` and `work project absorb`,
//! and the usual `work linkedin` draft or its date error.
//!
//! Python's `cmd_work_project` and `cmd_work_linkedin`
//! (`src/careerbrew/cli.py`), `work/project_import.py` and
//! `work/research.py` are the reference. Each handler serves only these
//! cases, all of them `ProjectError` lines (`error: <message>`, exit 2, one
//! `cli.error` row):
//! - `work project import <source>`, after taking the same
//!   `work/.projects.yaml.lock` Python's `@_writes` takes: a link that is not
//!   a Google Sheets link; a path that names no file; for a `.csv` or
//!   `.json` file outside the data root, a file that is not UTF-8, a sheet
//!   with no `name` column, a JSON file that is not a list of objects, more
//!   than 2000 rows, and the numbered problem list of `_parse` and
//!   `graph_problems` (in sheet order);
//! - `work project absorb <ref>` (no project name) when no project record
//!   exists and the ref is a task id, a tracker key or a `#channel`: the
//!   "no project matches" line `match_project` raises.
//!
//! - `work project import <file> [--dry-run]` (#452): a `.csv` file
//!   (CR or LF line ends; quoted cells read as Python's `csv.reader`
//!   reads them) or a `.json` file (a list of objects, or
//!   `{"projects": [...]}`, whose cells are strings, nulls, 64-bit
//!   integers, booleans or lists of those) outside the data root whose
//!   rows all pass `_parse` and `graph_problems`: the same records
//!   (`new_record` with a fresh `incarnation_id`, then title, group,
//!   parent, links and tracker sources), the same lines and the same
//!   `work.project` row, in a plaintext or a sealed data folder. Since
//!   rust-28n the text may hold non-ASCII letters: Python's Unicode
//!   `strip()`, `\s` and `lower()` are followed (`py_space`, `py_lower`).
//!   Since rust-29n (`rust29n_import.rs`): a file inside the data root
//!   (read through the vault store, sealed or not), any extension (only
//!   `.json` reads as JSON), universal newlines outside the root, JSON
//!   floats, big integers and objects (Python's `str()` and `repr()`), keys
//!   that meet after lowercasing (first place, last value), any ignored
//!   column name, values PyYAML escapes, and the cased letters of the
//!   scripts `import29::lower_same` lists.
//!
//! Every other form refuses (exit 64, Python runs it) before any write: a
//! Google Sheets link (a network read), JSON that `serde_json` rejects
//! (Python's message names its own parser) or that holds a lone surrogate
//! or non-ASCII text inside a value printed as a `repr`, a cased letter
//! `lower_same` does not list, an absorb with a project name or with projects saved
//! (the absorb write path serves those), and a terms source
//! (`sensitive-terms.txt`, `profile.yaml`, a plugin's terms) that
//! `machine_facts::terms_for` cannot read as Python does. Since
//! rust-29n every printed line goes through `privacy.redact` with those
//! terms, as Python's `say` does, so an initialized home (its example
//! `profile.yaml`) or a terms file no longer sends the run to Python.
//! The `work linkedin` forms `rust28m_linkedin.rs` does not serve call the
//! model route (or its fallback after a network try) and write a fresh
//! Fernet token, so they go to Python.
#[path = "rust29n_import.rs"]
mod import29;
#[path = "rust28m_linkedin.rs"]
mod linkedin_native;

use super::rust24::{get, load_projects, plain_map, said, vault_context, zone_safe, Pairs};
use super::Ctx;
use crate::args::Parsed;
use crate::{events, Outcome};
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28ework.rs`.
pub const COMMANDS: &[&str] = &[
    "work.project.import",
    "work.project.absorb",
    "work.linkedin",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28e-work",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // The usual `work linkedin` redacts its own lines (rust-28, #452).
    if name == "work.linkedin" {
        if ctx.plugins_present() && !ctx.root.join("plugins").is_dir() {
            return None;
        }
        if let Some(out) = linkedin_native::usual(args, ctx) {
            return Some(out);
        }
    }
    if !ctx.root.is_absolute() {
        return None;
    }
    // Read the terms before any write: a terms source this port cannot
    // read refuses here, and Python runs the whole command.
    let terms = redaction_terms(ctx)?;
    let out = match name {
        "work.project.import" => project_import(args, ctx),
        "work.project.absorb" => {
            project_absorb(args, ctx).or_else(|| super::rust28absorb::absorb(args, ctx))
        }
        "work.linkedin" => super::rust28absorb::linkedin(args, ctx),
        _ => None,
    }?;
    Some(redacted(out, &terms))
}

/// `privacy.sensitive_terms()`: the data root's terms file, the profile and
/// each plugin's terms, deduplicated, longest first. None when a source
/// could read differently from Python.
fn redaction_terms(ctx: &Ctx) -> Option<Vec<String>> {
    let plugins = super::machine_facts::plugins()?;
    // `sensitive_terms` already dedupes and sorts longest first.
    super::machine_facts::terms_for(ctx, &plugins)
}

/// Python's `say` on each printed line: `print(privacy.redact(text))`.
/// An error outcome (exit 2) is one `say` call, so its text is redacted as
/// a whole; every other outcome prints one `say` call per line.
fn redacted(mut out: Outcome, terms: &[String]) -> Outcome {
    if terms.is_empty() {
        return out;
    }
    let red = |text: &str| careerbrew_policy::outputs::redact(text, terms);
    out.stdout = if out.code != 0 {
        match out.stdout.strip_suffix('\n') {
            Some(text) => format!("{}\n", red(text)),
            None => red(&out.stdout),
        }
    } else {
        out.stdout
            .split_inclusive('\n')
            .map(|line| match line.strip_suffix('\n') {
                Some(text) => format!("{}\n", red(text)),
                None => red(line),
            })
            .collect()
    };
    out
}

/// `project_import.COLUMNS`, as the error lines print them.
const COLUMNS: &str = "name, title, group, parent, links, trackers";

fn sheet_refusal(ctx: &Ctx, message: &str) -> Option<Outcome> {
    let mut refusal = command_error(ctx, "connectorerror", message)?;
    refusal.stderr = format!("The plugin policy blocks this sheet ({message}). To import locally, download the sheet as CSV and import the file.\n");
    Some(refusal)
}

fn project_import(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let source = args.text("source")?;
    if source.is_empty()
        || !source.chars().all(careerbrew_policy::text::is_printable)
        || (!source.is_ascii() && !super::unowned::utf8_stdout())
    {
        return None;
    }
    if source.starts_with("https://docs.google.com/spreadsheets/d/") {
        let url = careerbrew_memory::project_import::sheet_csv_url(source).ok()?;
        let allowed = careerbrew_sources::allowed_hosts().ok()?;
        if let Err(blocked) = careerbrew_sources::http::check_host(&url, allowed.as_deref()) {
            // Python's `http_get` stops here, before any request.
            args.accept(&["dry_run"]);
            under_lock(ctx, || ())?;
            return sheet_refusal(ctx, &blocked.message);
        }
        let transport = careerbrew_sources::transport::Transport::from_env();
        let dry_run = args.flag("dry_run");
        return import_locked(ctx, || {
            let fetched = transport
                .within(std::time::Duration::from_secs(30))
                .get_bytes(&url, allowed.as_deref());
            const SHARE: &str = "fix: use File > Download > CSV and import the file (recommended); use a shared link only when the sheet's owner and your company policy allow it";
            let rows = match fetched {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    if text.trim_start_matches('\u{feff}').trim_start().starts_with('<') {
                        Err(format!("the link returned a sign-in page, not CSV: the sheet is private ({SHARE})"))
                    } else {
                        parse_input_rows(&text, false)?
                    }
                }
                Err(error) if error.class == "ConnectorError"
                    && error.message.ends_with(" is not in the plugin policy allowed_hosts") => {
                    return sheet_refusal(ctx, &error.message);
                }
                Err(error) => match error.status {
                    Some(status) => Err(format!("the sheet answered HTTP {status} ({SHARE})")),
                    None => Err(format!("could not reach docs.google.com ({}); download the sheet as CSV and import the file", error.class)),
                },
            };
            import_rows(rows, dry_run, ctx)
        });
    }
    if is_link(source) && source.to_ascii_lowercase().contains("docs.google.com") {
        return None;
    }
    let message = if is_link(source) {
        "import reads a .csv or .json file, or a Google Sheets link (https://docs.google.com/spreadsheets/d/<id>/...); for another site, download the sheet as CSV and import the file".to_owned()
    } else {
        let path = match crate::events::expand_user(source, std::env::var("HOME").ok()) {
            Some(path) => PathBuf::from(path),
            // The argument names an account explicitly. Use the same
            // password database lookup as the vault's file paths.
            None if source.starts_with('~') && !source.starts_with("~/") && source != "~" => {
                careerbrew_vault::keyfile::expand_user(source, std::path::Path::new("")).ok()?
            }
            None => return None,
        };
        if std::fs::symlink_metadata(&path).is_err() {
            format!("no file {source} (fix: give a .csv or .json file, or a Google Sheets link)")
        } else if path.is_file() {
            return import_file(&path, args.flag("dry_run"), ctx);
        } else {
            return None;
        }
    };
    args.accept(&["dry_run"]); // Nothing is imported.
    under_lock(ctx, || ())?;
    project_error(ctx, &message)
}

/// `re.match(r"^[a-z]+://", source, re.I)`.
fn is_link(source: &str) -> bool {
    match source.find("://") {
        Some(at) => at > 0 && source[..at].chars().all(|c| c.is_ascii_alphabetic()),
        None => false,
    }
}

fn project_absorb(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("second").is_some() {
        return None;
    }
    let reference = args.text("first")?;
    let norm = detect(reference)?;
    let work = ctx.root.join("work");
    if let Ok(meta) = std::fs::symlink_metadata(&work) {
        if !meta.is_dir() {
            return None;
        }
    }
    if std::fs::symlink_metadata(work.join("projects.yaml")).is_ok() {
        return None;
    }
    // `projects.path()` makes `work/` through `paths.sub`.
    make_dirs(&ctx.root, &["work"])?;
    project_error(
        ctx,
        &format!(
            "no project matches {norm} (fix: name it: careerbrew work project absorb <project> {norm})"
        ),
    )
}

/// `research.detect` for a task id, a tracker key or a `#channel` with
/// ASCII word characters; None for anything else.
fn detect(reference: &str) -> Option<String> {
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
            return Some(reference.to_owned());
        }
    }
    if let Some(rest) = reference.strip_prefix('#') {
        let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        if rest.is_empty() || !rest.chars().all(word) {
            return None;
        }
        let first = rest.chars().next()?;
        if matches!(first, 'C' | 'G' | 'D') && upper_digits(&rest[1..]) {
            return Some(rest.to_owned());
        }
        return Some(reference.to_owned());
    }
    if let Some((key, number)) = reference.split_once('-') {
        let mut chars = key.chars();
        let lead = chars.next().is_some_and(|c| c.is_ascii_uppercase());
        if lead
            && key.len() >= 2
            && upper_digits(&key[1..])
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
        {
            return Some(reference.to_owned());
        }
    }
    None
}

// ---------- helpers (private copies of the ones in `rust24.rs`) ----------

/// Printable ASCII only: it prints the same under every locale.
fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

/// Appends one row as `events.emit` writes it.
fn emit(ctx: &Ctx, event: &str, fields: &[(&str, &str)]) {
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
    pairs.extend(fields.iter().map(|(key, value)| (*key, quoted(value))));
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

/// `cli.main` on a caught `ProjectError`: one `cli.error` row,
/// `error: <message>`, exit 2, and no `cli.run` row.
fn project_error(ctx: &Ctx, message: &str) -> Option<Outcome> {
    command_error(ctx, "projecterror", message)
}

/// The same for another caught error class of a `work project` command.
fn command_error(ctx: &Ctx, class: &str, message: &str) -> Option<Outcome> {
    if !message.split('\n').all(printable) {
        return None;
    }
    emit(
        ctx,
        "cli.error",
        &[
            ("command", "work.project"),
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

fn make_dirs(root: &Path, parts: &[&str]) -> Option<()> {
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

/// Takes `work/.projects.yaml.lock` as `projects.locked()` does.
fn under_lock<T>(ctx: &Ctx, f: impl FnOnce() -> T) -> Option<T> {
    make_dirs(&ctx.root, &["work"])?;
    let lock = ctx.root.join("work").join(".projects.yaml.lock");
    careerbrew_vault::lock::with_exact_lock(&lock, f).ok()
}

// ---------- work project import: the write (#452) ----------

/// One checked row of `project_import._parse`.
struct Row {
    place: String,
    name: String,
    title: String,
    group: String,
    parent: String,
    links: Vec<String>,
    trackers: Vec<String>,
}

/// One cell the import reads: CSV text, a JSON string or null (empty
/// text), or a JSON list of strings.
enum Val {
    Text(String),
    /// The items' `str()` (None as empty text) and the list's `repr`.
    List(Vec<String>, String),
}

/// `(where, {column: cell})` for each row `_rows` keeps.
type RowIn = (String, Vec<(String, Val)>);

/// Ok((rows, ignored column names)) or Err(the `ProjectError` line).
type ReadRows = Result<(Vec<RowIn>, Vec<String>), String>;

/// `MAX_ROWS` of `project_import`.
const MAX_ROWS: usize = 2000;

/// The whitespace Python's `str.strip()`, `str.isspace()` and `\s` see:
/// Unicode `White_Space` plus the four ASCII separators `\x1c`-`\x1f`.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `str.lower()` where Rust's `to_lowercase` reads it the same
/// (`import29::lower_same`). None for any other cased letter, whose
/// mapping may differ between the two Unicode versions.
fn py_lower(text: &str) -> Option<String> {
    text.chars()
        .all(import29::lower_same)
        .then(|| text.to_lowercase())
}

/// `project_import.slug`: lowered, every run of other characters one dash,
/// no dash at either end (so `strip()` changes nothing).
fn slug(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut gap = false;
    for c in py_lower(text)?.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    Some(out)
}

/// `project_import._text`; None for a value whose `str()` Python would
/// print as a repr (a list).
fn text_of(value: Option<&Val>) -> Option<String> {
    match value {
        None => Some(String::new()),
        Some(Val::Text(s)) => Some(s.trim_matches(py_space).to_owned()),
        Some(Val::List(_, repr)) => Some(repr.trim_matches(py_space).to_owned()),
    }
}

/// `project_import._many`: a list keeps its items, text splits on
/// `[,;|\s]+`; empties dropped, the first of each kept.
fn many(value: Option<&Val>) -> Vec<String> {
    let items: Vec<String> = match value {
        None => Vec::new(),
        Some(Val::Text(s)) => s
            .split(|c: char| matches!(c, ',' | ';' | '|') || py_space(c))
            .map(str::to_owned)
            .collect(),
        Some(Val::List(items, _)) => items
            .iter()
            .map(|i| i.trim_matches(py_space).to_owned())
            .collect(),
    };
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !item.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// `{h: c for h, c in ...}`: a repeated column keeps its last cell.
fn cell<'a>(row: &'a [(String, Val)], key: &str) -> Option<&'a Val> {
    row.iter().rev().find(|(h, _)| h == key).map(|(_, v)| v)
}

/// Python's `csv.reader` (the excel dialect, not strict) over text read
/// through `io.StringIO`: the records, or None where Python raises
/// `csv.Error` or reads past the end inside a quoted field.
fn csv_records(text: &str) -> Option<Vec<Vec<String>>> {
    #[derive(Clone, Copy, PartialEq)]
    enum S {
        StartRecord,
        StartField,
        InField,
        InQuoted,
        QuoteInQuoted,
        EatCrnl,
    }
    // `csv.field_size_limit()`.
    const LIMIT: usize = 131_072;
    let mut out = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut s = S::StartRecord;
    for line in text.split_inclusive('\n') {
        // None is the end of the line (`EOL`).
        for c in line.chars().map(Some).chain(std::iter::once(None)) {
            let ends = |c: Option<char>| matches!(c, None | Some('\n' | '\r'));
            let after = |c: Option<char>| {
                if c.is_none() {
                    S::StartRecord
                } else {
                    S::EatCrnl
                }
            };
            if s == S::StartRecord {
                match c {
                    None => continue,
                    Some('\n' | '\r') => {
                        s = S::EatCrnl;
                        continue;
                    }
                    _ => s = S::StartField,
                }
            }
            match s {
                S::StartField | S::InField if ends(c) => {
                    fields.push(std::mem::take(&mut field));
                    s = after(c);
                }
                S::StartField if c == Some('"') => s = S::InQuoted,
                S::StartField | S::InField if c == Some(',') => {
                    fields.push(std::mem::take(&mut field));
                    s = S::StartField;
                }
                S::StartField | S::InField => {
                    field.push(c?);
                    s = S::InField;
                }
                S::InQuoted => match c {
                    None => {}
                    Some('"') => s = S::QuoteInQuoted,
                    Some(c) => field.push(c),
                },
                S::QuoteInQuoted => match c {
                    Some('"') => {
                        field.push('"');
                        s = S::InQuoted;
                    }
                    Some(',') => {
                        fields.push(std::mem::take(&mut field));
                        s = S::StartField;
                    }
                    c if ends(c) => {
                        fields.push(std::mem::take(&mut field));
                        s = after(c);
                    }
                    c => {
                        field.push(c?);
                        s = S::InField;
                    }
                },
                S::EatCrnl => match c {
                    Some('\n' | '\r') => {}
                    None => s = S::StartRecord,
                    Some(_) => return None,
                },
                S::StartRecord => unreachable!(),
            }
            if field.len() > LIMIT {
                return None;
            }
        }
        if s == S::StartRecord {
            out.push(std::mem::take(&mut fields));
        }
    }
    (s == S::StartRecord).then_some(out)
}

/// `_read` and `_rows` for a `.csv` or `.json` file outside the data
/// root: Ok((rows, ignored columns)) or Err(the `ProjectError` line); None
/// for anything Python may read another way.
fn read_rows(path: &Path, ctx: &Ctx) -> Option<ReadRows> {
    let name = path.file_name()?.to_str()?;
    let json = import29::json_suffix(name)?;
    let real = path.canonicalize().ok()?;
    let not_text = || {
        Some(Err(format!(
            "{name} is not a text file (fix: save the sheet as CSV, File > Download > CSV, and import that)"
        )))
    };
    let text = if real.starts_with(ctx.root.canonicalize().ok()?) {
        // `store.read_text`: a sealed file opens, and no newline changes.
        match vault_context()?.store().read_text(path, None, false) {
            Ok(text) => text.unwrap_or_default(),
            Err(StoreError::Utf8) => return not_text(),
            Err(_) => return None,
        }
    } else {
        let Ok(text) = String::from_utf8(std::fs::read(&real).ok()?) else {
            return not_text();
        };
        import29::universal_newlines(&text)
    };
    parse_input_rows(&text, json)
}

fn parse_input_rows(text: &str, json: bool) -> Option<ReadRows> {
    let text = text.trim_start_matches('\u{feff}');
    let (rows, ignored) = if json {
        match json_rows(text)? {
            Ok(found) => found,
            Err(message) => return Some(Err(message)),
        }
    } else {
        let records = csv_records(text)?;
        let header: Vec<String> = match records.first() {
            Some(h) => h
                .iter()
                .map(|c| py_lower(c.trim_matches(py_space)))
                .collect::<Option<_>>()?,
            None => Vec::new(),
        };
        if !header.iter().any(|h| h == "name") {
            return Some(Err(format!(
                "the sheet has no name column (fix: make the first row a header: {COLUMNS})"
            )));
        }
        let mut ignored: Vec<String> = header
            .iter()
            .filter(|h| !h.is_empty() && !is_column(h))
            .cloned()
            .collect();
        ignored.sort_unstable();
        ignored.dedup();
        let rows = records
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, cells)| cells.iter().any(|c| !c.trim_matches(py_space).is_empty()))
            .map(|(i, cells)| {
                let row = header
                    .iter()
                    .zip(cells)
                    .filter(|(h, _)| is_column(h))
                    .map(|(h, c)| (h.clone(), Val::Text(c.clone())))
                    .collect();
                (format!("row {}", i + 1), row)
            })
            .collect();
        (rows, ignored)
    };
    if rows.len() > MAX_ROWS {
        return Some(Err(format!(
            "the sheet has {} rows; import at most {MAX_ROWS} at a time",
            rows.len()
        )));
    }
    Some(Ok((rows, ignored)))
}

fn is_column(name: &str) -> bool {
    COLUMNS.split(", ").any(|c| c == name)
}

/// The JSON half of `_rows`, with objects in file order (`import29`);
/// None when `json.loads` fails (its message names Python's parser) or a
/// value's `str()` may differ.
fn json_rows(text: &str) -> Option<ReadRows> {
    use import29::Json;
    serde_json::from_str::<serde_json::Value>(text).ok()?;
    let data = match import29::parse(text)? {
        Json::Obj(pairs) => pairs
            .into_iter()
            .find(|(k, _)| k == "projects")
            .map_or(Json::Null, |(_, v)| v),
        other => other,
    };
    let shape = || -> Option<ReadRows> {
        Some(Err(
            "a JSON import is a list of objects, or {\"projects\": [...]}".to_owned(),
        ))
    };
    let Json::Arr(items) = data else {
        return shape();
    };
    if !items.iter().all(|i| matches!(i, Json::Obj(_))) {
        return shape();
    }
    let mut rows = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let Json::Obj(map) = item else {
            return None;
        };
        // `{str(k).strip().lower(): v ...}`: a key that meets an earlier
        // one keeps the first place and takes the last value.
        let mut found: Vec<(String, &Json)> = Vec::new();
        for (key, value) in map {
            let key = py_lower(key.trim_matches(py_space))?;
            match found.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => found.push((key, value)),
            }
        }
        let mut row: Vec<(String, Val)> = Vec::new();
        for (key, value) in found {
            if !keys.contains(&key) {
                keys.push(key.clone());
            }
            if !is_column(&key) {
                continue;
            }
            let val = match value {
                Json::Null => Val::Text(String::new()),
                Json::Arr(list) => {
                    let mut out = Vec::new();
                    for v in list {
                        out.push(match v {
                            Json::Null => String::new(),
                            v => import29::py_str(v)?,
                        });
                    }
                    Val::List(out, import29::py_repr(value)?)
                }
                other => Val::Text(import29::py_str(other)?),
            };
            row.push((key, val));
        }
        rows.push((format!("item {}", i + 1), row));
    }
    let mut ignored: Vec<String> = keys.into_iter().filter(|k| !is_column(k)).collect();
    ignored.sort_unstable();
    Some(Ok((rows, ignored)))
}

/// `project_import._parse`: the good rows and the problem lines; None for
/// a value Python would save with a control character (this module never
/// writes one).
fn parse_rows(rows: &[RowIn]) -> Option<(Vec<Row>, Vec<String>)> {
    let mut out: Vec<Row> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for (place, r) in rows {
        let name = slug(&text_of(cell(r, "name"))?)?;
        if name.is_empty() {
            problems.push(format!(
                "{place}: no name (fix: fill the name column, or delete the row)"
            ));
            continue;
        }
        if name.len() > 40 {
            problems.push(format!(
                "{place}: the name is longer than 40 characters (fix: shorten it)"
            ));
            continue;
        }
        if let Some((_, first)) = seen.iter().find(|(n, _)| *n == name) {
            problems.push(format!(
                "{place}: {name} is also {first} (fix: keep one row per project)"
            ));
            continue;
        }
        seen.push((name.clone(), place.clone()));
        let title = text_of(cell(r, "title"))?;
        let group = text_of(cell(r, "group"))?;
        let label = |value: &str, what: &str, limit: usize| -> Option<String> {
            (value.contains('\n') || value.chars().count() > limit).then(|| {
                format!("{place} ({name}): {what} is one line of at most {limit} characters")
            })
        };
        if let Some(problem) = label(&title, "title", 200).or_else(|| label(&group, "group", 60)) {
            problems.push(problem);
            continue;
        }
        let trackers = many(cell(r, "trackers"));
        if trackers.iter().any(|t| t.chars().count() > 200) {
            problems.push(format!(
                "{place} ({name}): a tracker is at most 200 characters"
            ));
            continue;
        }
        let mut links: Vec<String> = Vec::new();
        for link in many(cell(r, "links")) {
            let link = slug(&link)?;
            if !link.is_empty() && !links.contains(&link) {
                links.push(link);
            }
        }
        out.push(Row {
            place: place.clone(),
            parent: slug(&text_of(cell(r, "parent"))?)?,
            name,
            title,
            group,
            links,
            trackers,
        });
    }
    Some((out, problems))
}

fn str_of(value: Option<&Canon>) -> Option<String> {
    match value {
        None | Some(Canon::Null) => Some(String::new()),
        Some(Canon::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

/// `projects.graph_problems`: (project, problem) in Python's order; None
/// for a shape Python reads another way.
fn graph_problems(every: &[(String, Canon)]) -> Option<Vec<(String, String)>> {
    let mut sorted: Vec<&(String, Canon)> = every.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let known = |name: &str| every.iter().any(|(n, _)| n == name);
    let parent_of = |name: &str| -> Option<String> {
        let record = &every.iter().find(|(n, _)| n == name)?.1;
        str_of(get(plain_map(record)?, "parent"))
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, record) in &sorted {
        let pairs = plain_map(record)?;
        let parent = str_of(get(pairs, "parent"))?;
        if parent == *name {
            out.push((
                name.clone(),
                "a project cannot be its own parent".to_owned(),
            ));
        } else if !parent.is_empty() && !known(&parent) {
            out.push((
                name.clone(),
                format!("parent {parent} is not a project (fix: add {parent} first, or leave parent empty)"),
            ));
        }
        match get(pairs, "links") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(links)) => {
                for link in links {
                    let Canon::Str(link) = link else {
                        return None;
                    };
                    if link == name {
                        out.push((name.clone(), "a project cannot link to itself".to_owned()));
                    } else if !known(link) {
                        out.push((
                            name.clone(),
                            format!("link {link} is not a project (fix: add {link} first, or drop the link)"),
                        ));
                    }
                }
            }
            _ => return None,
        }
    }
    let mut loops: Vec<Vec<String>> = Vec::new();
    for (name, _) in &sorted {
        let mut chain = vec![name.clone()];
        let mut current = parent_of(name)?;
        while known(&current) && !chain.contains(&current) {
            chain.push(current.clone());
            current = parent_of(&current)?;
        }
        let Some(at) = chain.iter().position(|n| *n == current) else {
            continue;
        };
        if at == chain.len() - 1 {
            continue;
        }
        let mut members = chain[at..].to_vec();
        let shown = format!("{} -> {current}", members.join(" -> "));
        members.sort();
        if loops.contains(&members) {
            continue;
        }
        let least = members[0].clone();
        loops.push(members);
        out.push((
            least,
            format!("parents loop: {shown} (fix: clear one of these parents)"),
        ));
    }
    Some(out)
}

/// `calendar.now().astimezone(UTC).isoformat(timespec="seconds")`: the
/// `created_at` of a new record is UTC (`projects.py` schema docstring).
fn now_iso(ctx: &Ctx, store: &Store) -> Option<String> {
    use chrono::TimeZone;
    let settings = match store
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
    let at = match careerbrew_vault::clock::read() {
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

/// True when `json.dumps(value, sort_keys=True)` writes it: no date or
/// time, and every nested map has distinct string keys.
fn json_safe(value: &Canon) -> bool {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => false,
        Canon::List(items) => items.iter().all(json_safe),
        Canon::Map(_) => {
            plain_map(value).is_some_and(|pairs| pairs.iter().all(|(_, v)| json_safe(v)))
        }
        _ => true,
    }
}

fn canon_str(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

/// `p[key] = value`: a key already there keeps its place.
fn put(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, slot)) => *slot = value,
        None => pairs.push((canon_str(key), value)),
    }
}

/// The merged records and the added, updated, unchanged and new-source
/// counts of `project_import.run`.
struct Merged {
    every: Vec<(String, Canon)>,
    added: Vec<String>,
    updated: Vec<String>,
    unchanged: usize,
    sources: usize,
}

fn merge(
    mut every: Vec<(String, Canon)>,
    rows: &[Row],
    ids: &[String],
    stamp: &str,
) -> Option<Merged> {
    let (mut added, mut updated, mut unchanged, mut sources) = (Vec::new(), Vec::new(), 0, 0);
    let mut fresh = ids.iter();
    for row in rows {
        let new = !every.iter().any(|(n, _)| *n == row.name);
        if new {
            // `projects.new_record()`.
            let record = Canon::Map(vec![
                (canon_str("incarnation_id"), canon_str(fresh.next()?)),
                (canon_str("created_at"), canon_str(stamp)),
                (canon_str("memory"), canon_str("")),
                (canon_str("stale_after_days"), Canon::Int(7.into())),
                (canon_str("sources"), Canon::List(Vec::new())),
                (canon_str("tasks"), Canon::List(Vec::new())),
            ]);
            every.push((row.name.clone(), record));
        }
        let slot = &mut every.iter_mut().find(|(n, _)| *n == row.name)?.1;
        plain_map(slot)?;
        let Canon::Map(pairs) = slot else {
            return None;
        };
        // `json.dumps(p)` raises on a loaded date or time; Python's error.
        if !pairs.iter().all(|(_, value)| json_safe(value)) {
            return None;
        }
        let before = pairs.clone();
        for (key, value) in [
            ("title", &row.title),
            ("group", &row.group),
            ("parent", &row.parent),
        ] {
            if !value.is_empty() {
                put(pairs, key, canon_str(value));
            }
        }
        if !row.links.is_empty() {
            let links = row.links.iter().map(|l| canon_str(l)).collect();
            put(pairs, "links", Canon::List(links));
        }
        let list = pairs
            .iter_mut()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == "sources"))
            .map(|(_, v)| v);
        let Some(Canon::List(list)) = list else {
            return None;
        };
        for reference in &row.trackers {
            let mut have = false;
            for source in list.iter() {
                let source = plain_map(source)?;
                if *get(source, "kind")? == canon_str("tracker")
                    && *get(source, "ref")? == canon_str(reference)
                {
                    have = true;
                }
            }
            if !have {
                list.push(Canon::Map(vec![
                    (canon_str("kind"), canon_str("tracker")),
                    (canon_str("ref"), canon_str(reference)),
                    (canon_str("checked_at"), Canon::Null),
                    (canon_str("status"), canon_str("")),
                ]));
                sources += 1;
            }
        }
        if new {
            added.push(row.name.clone());
        } else if *pairs != before {
            updated.push(row.name.clone());
        } else {
            unchanged += 1;
        }
    }
    Some(Merged {
        every,
        added,
        updated,
        unchanged,
        sources,
    })
}

/// `work project import <file>` for a `.csv` or `.json` file outside the
/// data root: its read errors, its numbered problem list, and the write
/// (or, with `--dry-run`, the check) of its rows.
fn import_file(path: &Path, dry_run: bool, ctx: &Ctx) -> Option<Outcome> {
    import_locked(ctx, || import_rows(read_rows(path, ctx)?, dry_run, ctx))
}

/// Python holds the project lock while reading the sheet and applying it.
fn import_locked(ctx: &Ctx, import: impl FnOnce() -> Option<Outcome>) -> Option<Outcome> {
    if !super::record_state::usable(&ctx.root, &ctx.root.join("work/.projects.yaml.lock")) {
        return None;
    }
    under_lock(ctx, import)
        .flatten()
        .or_else(|| project_error(ctx, "could not finish importing the project sheet; check work project list before trying again"))
}

fn import_rows(input: ReadRows, dry_run: bool, ctx: &Ctx) -> Option<Outcome> {
    let (rows, ignored) = match input {
        Ok(found) => found,
        Err(message) => return project_error(ctx, &message),
    };
    let (parsed, problems) = parse_rows(&rows)?;
    let vault = vault_context()?;
    let store = vault.store();
    let work = ctx.root.join("work");
    if let Ok(meta) = std::fs::symlink_metadata(&work) {
        if !meta.is_dir() {
            return None;
        }
    }
    let stamp = now_iso(ctx, &store)?;
    // Python draws one fresh incarnation id per imported row.
    let ids: Vec<String> = parsed
        .iter()
        .map(|_| {
            careerbrew_projects::projects::new_record()["incarnation_id"]
                .as_str()
                .map(str::to_owned)
        })
        .collect::<Option<_>>()?;
    // Ok(merged) to save, or Err(the `ProjectError` line).
    let plan = || -> Option<Result<Merged, String>> {
        let merged = merge(load_projects(&store, &ctx.root)?, &parsed, &ids, &stamp)?;
        let mut all = problems.clone();
        for (name, message) in graph_problems(&merged.every)? {
            all.push(match parsed.iter().find(|r| r.name == name) {
                Some(row) => format!("{} ({name}): {message}", row.place),
                None => format!("{name}: {message}"),
            });
        }
        if !all.is_empty() {
            // `problems.sort(key=...)`: by row or item number, stable.
            let key = |line: &String| -> u64 {
                let rest = line
                    .strip_prefix("row ")
                    .or_else(|| line.strip_prefix("item "));
                rest.and_then(|r| {
                    let digits: String = r.chars().take_while(char::is_ascii_digit).collect();
                    digits.parse().ok()
                })
                .unwrap_or(0)
            };
            all.sort_by_key(key);
            return Some(Err(format!(
                "{} problem(s), nothing imported:\n  {}",
                all.len(),
                all.join("\n  ")
            )));
        }
        if parsed.is_empty() {
            return Some(Err(format!(
                "no project rows (fix: one row per project under a header: {COLUMNS})"
            )));
        }
        Some(Ok(merged))
    };
    let done = match plan()? {
        Ok(done) => done,
        Err(message) => return project_error(ctx, &message),
    };
    if !dry_run {
        let projects = done
            .every
            .iter()
            .map(|(name, record)| (canon_str(name), record.clone()))
            .collect();
        let yaml = crate::pyyaml::safe_dump(&Canon::Map(vec![(
            canon_str("projects"),
            Canon::Map(projects),
        )]))?;
        store.write_text(&work.join("projects.yaml"), &yaml).ok()?;
    }
    if !dry_run {
        emit_raw(
            ctx,
            "work.project",
            &[
                ("action", quoted("import")),
                ("added", done.added.len().to_string()),
                ("count", parsed.len().to_string()),
                ("status", quoted("ok")),
                ("updated", done.updated.len().to_string()),
            ],
        );
    }
    let mut out = format!(
        "{}{} row(s): {} added, {} updated, {} unchanged, {} tracker source(s) added\n",
        if dry_run { "dry run: " } else { "" },
        parsed.len(),
        done.added.len(),
        done.updated.len(),
        done.unchanged,
        done.sources,
    );
    for (key, names) in [("added", &done.added), ("updated", &done.updated)] {
        if !names.is_empty() {
            out.push_str(&format!("  {key}: {}\n", names.join(", ")));
        }
    }
    if !ignored.is_empty() {
        out.push_str(&format!(
            "  ignored columns: {} (import reads {COLUMNS})\n",
            ignored.join(", ")
        ));
    }
    out.push_str(if dry_run {
        "nothing written: run it again without --dry-run to save\n"
    } else {
        "see them: careerbrew work project list, or the Work view\n"
    });
    said(out, 0)
}

/// Appends one row whose field values are already JSON text.
fn emit_raw(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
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
    pairs.extend(fields.iter().cloned());
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let body: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("{}: {value}", quoted(key)))
        .collect();
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(format!("{{{}}}\n", body.join(", ")).as_bytes());
    }
}
