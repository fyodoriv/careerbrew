//! Native CLI handlers owned by `rust-28e` (issue #390), work group: the
//! certain error cases of `work project import` and `work project absorb`,
//! and `work linkedin`, which always refuses.
//!
//! Python's `cmd_work_project` and `cmd_work_linkedin`
//! (`src/careerbrew/cli.py`), `work/project_import.py` and
//! `work/research.py` are the reference. Each handler serves only these
//! cases, all of them `ProjectError` lines (`error: <message>`, exit 2, one
//! `cli.error` row):
//! - `work project import <source>`, after taking the same
//!   `work/.projects.yaml.lock` Python's `@_writes` takes: a link that is not
//!   a Google Sheets link; a path that names no file; a `.csv` file outside
//!   the data root whose header row has no `name` column;
//! - `work project absorb <ref>` (no project name) when no project record
//!   exists and the ref is a task id, a tracker key or a `#channel`: the
//!   "no project matches" line `match_project` raises.
//!
//! Every other form refuses (exit 64, Python runs it) before any write: a
//! Google Sheets link (a network read), a JSON or data-root file, a sheet
//! with a `name` column (a project write), an absorb with a project name or
//! with projects saved, a ref that is a link or a file, any text that is not
//! printable ASCII, and a redaction input. `work linkedin` always calls the
//! model route (or its fallback after a network try) and writes a fresh
//! Fernet token, so it always goes to Python.
use super::Ctx;
use crate::args::Parsed;
use crate::{events, Outcome};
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

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.redact_inputs_present() || !ctx.root.is_absolute() {
        return None;
    }
    match name {
        "work.project.import" => project_import(args, ctx),
        "work.project.absorb" => project_absorb(args, ctx),
        _ => None,
    }
}

/// `project_import.COLUMNS`, as the error lines print them.
const COLUMNS: &str = "name, title, group, parent, links, trackers";

fn project_import(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let source = args.text("source")?;
    if source.is_empty() || !printable(source) || source.trim() != source {
        return None;
    }
    if source.starts_with('~') || source.to_ascii_lowercase().contains("docs.google.com") {
        return None;
    }
    let message = if is_link(source) {
        "import reads a .csv or .json file, or a Google Sheets link (https://docs.google.com/spreadsheets/d/<id>/...); for another site, download the sheet as CSV and import the file".to_owned()
    } else {
        let path = Path::new(source);
        if std::fs::symlink_metadata(path).is_err() {
            format!("no file {source} (fix: give a .csv or .json file, or a Google Sheets link)")
        } else if path.is_file() {
            csv_without_name(path, ctx)?
        } else {
            return None;
        }
    };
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

/// The "no name column" line for a plain `.csv` file outside the data root
/// whose first line is a simple header (no quotes, no `\r`).
fn csv_without_name(path: &Path, ctx: &Ctx) -> Option<String> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("csv") {
        return None;
    }
    let real = path.canonicalize().ok()?;
    let root = ctx.root.canonicalize().ok()?;
    if real.starts_with(&root) {
        return None;
    }
    let bytes = std::fs::read(&real).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    if text.starts_with('\u{feff}') {
        return None;
    }
    if !text.chars().all(|c| c == '\n' || (' '..='~').contains(&c)) {
        return None;
    }
    let header = text.split('\n').next()?;
    if header.trim().is_empty() || header.contains('"') {
        return None;
    }
    if header
        .split(',')
        .any(|cell| cell.trim().to_ascii_lowercase() == "name")
    {
        return None;
    }
    Some(format!(
        "the sheet has no name column (fix: make the first row a header: {COLUMNS})"
    ))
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
    if !printable(message) {
        return None;
    }
    emit(
        ctx,
        "cli.error",
        &[
            ("command", "work.project"),
            ("error", "projecterror"),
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
