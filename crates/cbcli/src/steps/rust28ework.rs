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
//! - `work project import <file.csv> [--dry-run]` (#452): a plain CSV file
//!   outside the data root (printable ASCII, no quotes) with a `name` column
//!   whose rows all pass `_parse` and `graph_problems`: the same records
//!   (`new_record` with a fresh `incarnation_id`, then title, group, parent,
//!   links and tracker sources), the same lines and the same `work.project`
//!   row, in a plaintext or a sealed data folder.
//!
//! Every other form refuses (exit 64, Python runs it) before any write: a
//! Google Sheets link (a network read), a JSON or data-root file, a sheet
//! with a row problem, an absorb with a project name or
//! with projects saved, a ref that is a link or a file, any text that is not
//! printable ASCII, and a redaction input. `work linkedin` always calls the
//! model route (or its fallback after a network try) and writes a fresh
//! Fernet token, so it always goes to Python.
use super::rust24::{get, load_projects, plain_map, said, vault_context, zone_safe, Pairs};
use super::Ctx;
use crate::args::Parsed;
use crate::{events, Outcome};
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

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.redact_inputs_present() || !ctx.root.is_absolute() {
        return None;
    }
    match name {
        "work.project.import" => project_import(args, ctx),
        "work.project.absorb" => {
            project_absorb(args, ctx).or_else(|| super::rust28absorb::absorb(args, ctx))
        }
        "work.linkedin" => super::rust28absorb::linkedin(args, ctx),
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
            match csv_without_name(path, ctx) {
                Some(message) => message,
                None => return import_write(path, args.flag("dry_run"), ctx),
            }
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
        .any(|cell| cell.trim().eq_ignore_ascii_case("name"))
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

// ---------- work project import: the write (#452) ----------

/// One checked row of `project_import._parse`.
struct Row {
    name: String,
    title: String,
    group: String,
    parent: String,
    links: Vec<String>,
    trackers: Vec<String>,
}

/// `project_import.slug` of printable ASCII text.
fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in text.trim_matches(' ').to_ascii_lowercase().chars() {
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
    out
}

/// `project_import._many` on a cell: split on `[,;|\s]+`, keep the first of
/// each, drop empties (the text is printable ASCII, so `\s` is a space).
fn many(cell: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in cell.split([',', ';', '|', ' ']) {
        if !item.is_empty() && !out.iter().any(|x| x == item) {
            out.push(item.to_owned());
        }
    }
    out
}

/// The header and data rows of a plain CSV file outside the data root;
/// None when a line needs the `csv` module's quoting rules.
fn plain_csv(path: &Path, ctx: &Ctx) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("csv") {
        return None;
    }
    let real = path.canonicalize().ok()?;
    if real.starts_with(ctx.root.canonicalize().ok()?) {
        return None;
    }
    let text = String::from_utf8(std::fs::read(&real).ok()?).ok()?;
    if text.contains('"') || !text.chars().all(|c| c == '\n' || (' '..='~').contains(&c)) {
        return None;
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut lines = lines.into_iter();
    let header = lines
        .next()?
        .split(',')
        .map(|h| h.trim_matches(' ').to_ascii_lowercase())
        .collect();
    let rows = lines
        .filter(|line| !line.is_empty())
        .map(|line| line.split(',').map(str::to_owned).collect())
        .collect();
    Some((header, rows))
}

/// `_rows` and `_parse` for a CSV file; None when any row has a problem
/// (Python prints the numbered problem list).
fn parse_rows(header: &[String], rows: &[Vec<String>]) -> Option<Vec<Row>> {
    let mut out: Vec<Row> = Vec::new();
    for cells in rows {
        if cells.iter().all(|c| c.trim_matches(' ').is_empty()) {
            continue;
        }
        // `{h: c for h, c in zip(header, cells)}`: a repeated column keeps
        // its last cell.
        let cell = |key: &str| -> String {
            let mut found = String::new();
            for (h, c) in header.iter().zip(cells) {
                if h == key {
                    found = c.trim_matches(' ').to_owned();
                }
            }
            found
        };
        let name = slug(&cell("name"));
        if name.is_empty() || name.len() > 40 || out.iter().any(|r| r.name == name) {
            return None;
        }
        let (title, group) = (cell("title"), cell("group"));
        if title.len() > 200 || group.len() > 60 {
            return None;
        }
        let trackers = many(&cell("trackers"));
        if trackers.iter().any(|t| t.len() > 200) {
            return None;
        }
        let mut links: Vec<String> = Vec::new();
        for link in many(&cell("links")).iter().map(|l| slug(l)) {
            if !link.is_empty() && !links.contains(&link) {
                links.push(link);
            }
        }
        out.push(Row {
            parent: slug(&cell("parent")),
            name,
            title,
            group,
            links,
            trackers,
        });
    }
    if out.len() > 2000 {
        return None;
    }
    Some(out)
}

fn str_of(value: Option<&Canon>) -> Option<String> {
    match value {
        None | Some(Canon::Null) => Some(String::new()),
        Some(Canon::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

/// True when `projects.graph_problems` finds nothing; None for a shape
/// Python reads another way.
fn graph_ok(every: &[(String, Canon)]) -> Option<bool> {
    let known = |name: &str| every.iter().any(|(n, _)| n == name);
    let parent_of = |name: &str| -> Option<String> {
        let record = &every.iter().find(|(n, _)| n == name)?.1;
        str_of(get(plain_map(record)?, "parent"))
    };
    for (name, record) in every {
        let pairs = plain_map(record)?;
        let parent = str_of(get(pairs, "parent"))?;
        if parent == *name || (!parent.is_empty() && !known(&parent)) {
            return Some(false);
        }
        match get(pairs, "links") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(links)) => {
                for link in links {
                    let Canon::Str(link) = link else {
                        return None;
                    };
                    if link == name || !known(link) {
                        return Some(false);
                    }
                }
            }
            _ => return None,
        }
        let mut chain = vec![name.clone()];
        let mut current = parent;
        while known(&current) && !chain.contains(&current) {
            chain.push(current.clone());
            current = parent_of(&current)?;
        }
        if chain.contains(&current) {
            return Some(false);
        }
    }
    Some(true)
}

/// `calendar.now().isoformat(timespec="seconds")`.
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
    let at = match std::env::var("CAREERBREW_NOW") {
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
    Some(at.format("%Y-%m-%dT%H:%M:%S%:z").to_string())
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

/// `work project import <file.csv>` that saves (or, with `--dry-run`,
/// checks) its rows.
fn import_write(path: &Path, dry_run: bool, ctx: &Ctx) -> Option<Outcome> {
    let (header, rows) = plain_csv(path, ctx)?;
    if !header.iter().any(|h| h == "name") {
        return None;
    }
    let parsed = parse_rows(&header, &rows)?;
    if parsed.is_empty() {
        return None;
    }
    let vault = vault_context()?;
    let store = vault.store();
    let work = ctx.root.join("work");
    if let Ok(meta) = std::fs::symlink_metadata(&work) {
        if !meta.is_dir() {
            return None;
        }
    }
    let stamp = now_iso(ctx, &store)?;
    // One fresh `uuid4().hex` per row, drawn before the lock so the plan
    // made before and under it is the same.
    let ids: Vec<String> = parsed
        .iter()
        .map(|_| {
            careerbrew_projects::projects::new_record()["incarnation_id"]
                .as_str()
                .map(str::to_owned)
        })
        .collect::<Option<_>>()?;
    let plan = || -> Option<Merged> {
        let merged = merge(load_projects(&store, &ctx.root)?, &parsed, &ids, &stamp)?;
        graph_ok(&merged.every)?.then_some(merged)
    };
    plan()?;
    let file = work.join("projects.yaml");
    let done = under_lock(ctx, || -> Option<Merged> {
        let merged = plan()?;
        if !dry_run {
            let projects = merged
                .every
                .iter()
                .map(|(name, record)| (canon_str(name), record.clone()))
                .collect();
            let yaml = crate::pyyaml::safe_dump(&Canon::Map(vec![(
                canon_str("projects"),
                Canon::Map(projects),
            )]))?;
            store.write_text(&file, &yaml).ok()?;
        }
        Some(merged)
    })??;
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
    let mut ignored: Vec<&str> = header
        .iter()
        .map(String::as_str)
        .filter(|h| !h.is_empty() && !COLUMNS.split(", ").any(|c| c == *h))
        .collect();
    ignored.sort_unstable();
    ignored.dedup();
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
