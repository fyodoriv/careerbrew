//! The write path of `work project absorb` and the `--since` check of
//! `work linkedin`, served for `rust-28e` (#452) through
//! `rust28ework::run`, which owns both route keys.
//!
//! Python's `cmd_work_project` (`absorb`), `cmd_work_linkedin`
//! (`src/careerbrew/cli.py`), `research.absorb` and `research.match_project`
//! (`work/research.py`), and the `@_writes` writers `link_task`,
//! `add_source` and `check` (`work/projects.py`) are the reference.
//!
//! `work project absorb [<project>] <ref>` is served (with a plugin
//! installed too: its merged policy decides `may_show_business`) for
//! every ref `research.detect` reads (a task id, a tracker
//! key, a `#channel`, a link, a local file or `owner/repo`; see
//! `rust28absorb_link.rs`), and when the saved projects have the shapes
//! Python reads:
//! - a task id: `link_task` under the project lock (its errors too), in a
//!   terminal run as well (Python reads nothing for a task);
//! - any other ref: `add_source` when the source is new (only when
//!   `normalize_sources` would change nothing), then, when stdout is no
//!   terminal (so `may_show_business()` is false and nothing is read),
//!   `check` with the "ref only" status, stamped with `calendar.now()` in
//!   UTC; a source the owner marked as a reference, or a link to a sign-in
//!   host, only gets its note (in a terminal run too);
//! - the "no project matches", tie and unknown-project lines, which Python
//!   raises before any writer, so no lock is taken.
//!
//! An authorized local document read can count key lines for a named
//! project with no memory path or parent. Connector and web reads still
//! go to Python.
//!
//! The writes take `work/.projects.yaml.lock` as `projects.locked()` does,
//! decide again from the records read under it, and save only when both
//! plans agree. A sealed folder is written through the vault store too.
//!
//! Since rust-29n a ref with white space around it is stripped first, as
//! `detect` strips it, and a ref `detect` cannot tell prints its
//! `ReadError` line (`rust29n_absorb.rs`).
//!
//! `work project source <name> <kind> <ref>` (routed by `rust24`) adds a
//! source with the same `_source_ref` and normalize checks (#452).
//!
//! `work linkedin --since <text>` that is not a `YYYY-MM-DD` date prints
//! Python's line (exit 2). Every other linkedin form calls the model route
//! and goes to Python.
#[path = "rust28absorb_link.rs"]
pub(super) mod refs;
pub(super) use refs::{checkable, no_reader, stand_in};
#[path = "rust29n_absorb.rs"]
mod rest29;

use super::rust24::{
    absent, emit_json, get, get_mut, load_projects, make_dirs, plain_map, pop, printable,
    project_error, put, quoted, record_mut, said, save_yaml, task_ids, truthy, under_lock,
    unknown_text, vault_context, zone_safe, Pairs,
};
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;

/// The status `research.absorb` stamps when reading business data is off.
const REF_ONLY: &str = "absorbed: ref only (reading business data is off)";

/// What one absorb does with the records it loaded.
struct MemoryWrite {
    path: String,
    header: String,
    notes: Vec<String>,
    added_source: Option<String>,
}

enum Plan {
    /// A `ProjectError`; `locked` when a `@_writes` writer raises it.
    Error { message: String, locked: bool },
    /// Lines only: nothing is written and no lock is taken.
    Print(String),
    /// The `projects.yaml` text to save, the lines, and the event rows.
    Save {
        yaml: String,
        out: String,
        events: Vec<Vec<(&'static str, String)>>,
        memory: Option<MemoryWrite>,
    },
}

/// The first 20,000 characters of a file, the part a project name is looked
/// for in. A file of any size is read only that far.
fn head(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    // A character takes four bytes at most.
    let file = std::fs::File::open(path).ok()?;
    file.take(4 * 20_000).read_to_end(&mut bytes).ok()?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        // The cut may fall inside a character.
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let text = text.replace("\r\n", "\n");
    Some(text.chars().take(20_000).collect())
}

/// `work project absorb [<project>] <ref>`.
pub(super) fn absorb(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // `read_allowed=may_show_business()`: false only with no terminal, no
    // owner UI (never on the CLI) and no plugin policy. When the merged
    // plugin policy allows reading, use the same path as a terminal run.
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let terminal = ctx.terminal() || policy.get("agent_may_read_business")?.as_bool()?;
    let reading = super::rust24::project_reading(ctx, &policy)?;
    let (terms, _) = ctx.scan_terms()?;
    let first = args.text("first")?;
    // `(a.first, a.second) if a.second else (None, a.first)`.
    let (named, reference) = match args.text("second").filter(|s| !s.is_empty()) {
        Some(second) => (Some(first).filter(|n| !n.is_empty()), second),
        None => (None, first),
    };
    if named.is_some_and(|n| !printable(n)) {
        return None;
    }
    // `research.detect` strips the ref, then may raise `ReadError`.
    let reference = rest29::py_strip(reference);
    let (kind, norm) = match refs::detect(reference)? {
        Ok(found) => found,
        Err(()) => return rest29::read_error(ctx, reference),
    };
    let local_doc = kind == "doc" && std::path::Path::new(&norm).is_absolute();
    let document = if terminal && local_doc && named.is_none() {
        let path = std::path::Path::new(&norm);
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(head(path)?)
    } else {
        None
    };
    let vault = vault_context()?;
    let store = vault.store();
    let work = ctx.root.join("work");
    if !(work.is_dir() || absent(&work)) {
        return None;
    }
    let stamp = if kind == "task" {
        String::new()
    } else {
        utc_now(ctx, &store)?
    };
    // Read a live connector once, outside the project writer lock.
    let fetched = std::cell::OnceCell::new();
    let plan = || -> Option<Plan> {
        let every = load_projects(&store, &ctx.root)?;
        let name = match named {
            Some(name) => name.to_owned(),
            None => match matched(&every, kind, &norm, document.as_deref())? {
                Ok(name) => name,
                Err(message) => {
                    return Some(Plan::Error {
                        message,
                        locked: false,
                    })
                }
            },
        };
        if kind == "task" {
            link(&store, ctx, every, &name, &norm)
        } else {
            let read_notes = || {
                if local_doc {
                    let title = std::path::Path::new(&norm)
                        .file_name()?
                        .to_str()?
                        .to_owned();
                    let notes = local_notes(&store, &ctx.root, kind, &norm, &terms)?;
                    return Some(notes.map(|notes| (title, notes)));
                }
                if reading.reader(kind, &norm)? != "careerbrew" {
                    return None;
                }
                fetched
                    .get_or_init(|| match kind {
                        "repo" => Some(match super::rust24::repo_pulls(&vault, &norm)? {
                            Ok(pulls) => Ok((norm.clone(), pull_notes(&pulls, &terms)?)),
                            Err(reason) => Err(reason),
                        }),
                        "url" => Some(
                            super::rust24::github_item_notes(&vault, &norm, &terms)?
                                .map(|item| (item.title, item.notes)),
                        ),
                        "tracker" | "chat" | "doc" => Some(
                            super::rust24::project_network_read(&vault, kind, &norm, None, &terms)?
                                .map(|read| (read.title, read.notes)),
                        ),
                        _ => None,
                    })
                    .clone()
            };
            let unavailable = reading.unreadable_reason(&norm, kind)?;
            add_and_check(
                every,
                &name,
                (kind, &norm),
                &stamp,
                terminal,
                unavailable,
                read_notes,
                &terms,
            )
        }
    };
    let first = plan()?;
    if let Plan::Save {
        memory: Some(memory),
        ..
    } = &first
    {
        let work = ctx.root.join("work");
        for name in [
            ".projects.yaml.lock",
            ".memory-sync.lock",
            "memory-sync.json",
        ] {
            if !super::record_state::usable(&ctx.root, &work.join(name)) {
                return None;
            }
        }
        let doc = local_doc.then_some(norm.as_str());
        usable_notes(ctx, &memory.path, doc)?;
        super::rust16::pin_clock(&ctx.root)?;
        return Some(save_memory(ctx, &store, doc, plan));
    }
    match &first {
        Plan::Error {
            message,
            locked: false,
        } => {
            make_dirs(&ctx.root, &["work"])?;
            project_error(ctx, message)
        }
        Plan::Print(out) => {
            make_dirs(&ctx.root, &["work"])?;
            said(out.clone(), 0)
        }
        _ => {
            let file = work.join("projects.yaml");
            if !super::record_state::usable(&ctx.root, &work.join(".projects.yaml.lock")) {
                return None;
            }
            let error = || {
                project_error(ctx, "could not confirm the project write; check work project show before trying again")
            };
            let done = under_lock(ctx, || -> Option<Plan> {
                let again = plan()?;
                if matches!(again, Plan::Save { memory: Some(_), .. }) {
                    return None;
                }
                if let Plan::Save { yaml, .. } = &again {
                    if store.write_text(&file, yaml).is_err() {
                        return Some(Plan::Error {
                            message: "could not confirm the project write; check work project show before trying again".into(),
                            locked: true,
                        });
                    }
                }
                Some(again)
            }).flatten();
            let Some(done) = done else { return error() };
            match done {
                Plan::Save { out, events, .. } => {
                    for fields in &events {
                        emit_json(ctx, "work.project", fields);
                    }
                    said(out, 0)
                }
                Plan::Error { message, .. } => project_error(ctx, &message),
                Plan::Print(out) => said(out, 0),
            }
        }
    }
}

/// `projects.link_task(name, task_id)`, then absorb's line.
fn link(
    store: &Store,
    ctx: &Ctx,
    mut every: Vec<(String, Canon)>,
    name: &str,
    task: &str,
) -> Option<Plan> {
    let ids = task_ids(store, &ctx.root)?;
    if !ids.iter().any(|id| id == task) {
        return Some(Plan::Error {
            message: format!(
                "unknown task {task} (fix: `careerbrew work task \"<title>\" --hours <h>` first)"
            ),
            locked: true,
        });
    }
    if let Some(message) = unknown_text(&every, name)? {
        return Some(Plan::Error {
            message,
            locked: true,
        });
    }
    let record = record_mut(&mut every, name)?;
    let Some(Canon::List(tasks)) = get_mut(record, "tasks") else {
        return None;
    };
    let id = Canon::Str(task.into());
    if !tasks.contains(&id) {
        tasks.push(id);
    }
    Some(Plan::Save {
        yaml: save_yaml(&every)?,
        out: format!("absorbed task {task} into {name}\n"),
        events: Vec::new(),
        memory: None,
    })
}

/// A source's `kind` and `ref`, when both are strings.
pub(super) fn kind_ref(source: &Canon) -> Option<(&str, &str)> {
    let pairs = plain_map(source)?;
    match (get(pairs, "kind")?, get(pairs, "ref")?) {
        (Canon::Str(kind), Canon::Str(reference)) => Some((kind, reference)),
        _ => None,
    }
}

/// A record's `sources` list, every one a map with string kind and ref.
fn sources_of(record: &Canon) -> Option<&Vec<Canon>> {
    match get(plain_map(record)?, "sources")? {
        Canon::List(items) if items.iter().all(|s| kind_ref(s).is_some()) => Some(items),
        _ => None,
    }
}

/// `research.absorb` for any ref but a task: `add_source` when it is new,
/// then the reference note, or (reading off) `check` with "ref only".
#[allow(clippy::too_many_arguments)]
fn add_and_check(
    mut every: Vec<(String, Canon)>,
    name: &str,
    (kind, norm): (&str, &str),
    stamp: &str,
    terminal: bool,
    unavailable: String,
    read_notes: impl FnOnce() -> Option<Result<(String, Vec<String>), String>>,
    terms: &[String],
) -> Option<Plan> {
    // `projects._get(projects._load(), name)`, before any writer.
    if let Some(message) = unknown_text(&every, name)? {
        return Some(Plan::Error {
            message,
            locked: false,
        });
    }
    let sources = sources_of(&every.iter().find(|(n, _)| n == name)?.1)?;
    let exists = sources.iter().any(|s| kind_ref(s) == Some((kind, norm)));
    let mut events = Vec::new();
    if !exists {
        // `add_source`: `_source_ref(kind, ref)` keeps the ref, and
        // `normalize_sources()` must change nothing.
        if refs::source_ref(kind, norm)? != Ok(norm.to_owned()) {
            return None;
        }
        normalized_already(&every)?;
        append_source(&mut every, name, kind, norm)?;
        events.push(vec![("action", quoted("source")), ("status", quoted("ok"))]);
    }
    let lines = |note: &str| format!("absorbed {kind} {norm} into {name}\nnote: {note}\n");
    let memory_path = if terminal {
        let projects = careerbrew_setup::value::from_canon(&Canon::Map(
            every
                .iter()
                .map(|(n, p)| (Canon::Str(n.clone()), p.clone()))
                .collect(),
        ));
        careerbrew_projects::projects::notes_path(&projects, name)
    } else {
        String::new()
    };
    let source_yaml = (!exists && !memory_path.is_empty()).then(|| save_yaml(&every));
    let record = record_mut(&mut every, name)?;
    let own_memory = get(record, "memory").is_some_and(truthy);
    let Some(Canon::List(list)) = get_mut(record, "sources") else {
        return None;
    };
    let src = list.iter().find(|s| kind_ref(s) == Some((kind, norm)))?;
    // `projects.reference_reason(src)`: the owner's choice wins.
    let why = match get(plain_map(src)?, "reference") {
        Some(Canon::Bool(true)) => "marked as a reference".to_owned(),
        Some(Canon::Bool(false)) => String::new(),
        _ => unavailable,
    };
    if !why.is_empty() {
        let out = lines(&format!(
            "kept as a reference ({why}): careerbrew never reads it and it never goes stale"
        ));
        if events.is_empty() {
            return Some(Plan::Print(out));
        }
        return Some(Plan::Save {
            yaml: save_yaml(&every)?,
            out,
            events,
            memory: None,
        });
    }
    let (notes, memory) = if terminal {
        let (title, notes) = match read_notes()? {
            Ok(read) => read,
            // `research.absorb` records the reason: `mark_unreadable`.
            Err(reason) => {
                let kept = careerbrew_policy::outputs::cut(&reason, 200, terms);
                for source in list.iter_mut() {
                    let Canon::Map(pairs) = source else {
                        return None;
                    };
                    if get(pairs, "ref") == Some(&Canon::Str(norm.into())) {
                        put(pairs, "stale_reason", Canon::Str(kept.clone()));
                    }
                }
                return Some(Plan::Save {
                    yaml: save_yaml(&every)?,
                    out: lines(&reason),
                    events,
                    memory: None,
                });
            }
        };
        let count = notes.len();
        let memory = if notes.is_empty() || memory_path.is_empty() {
            None
        } else {
            let title = careerbrew_policy::outputs::cut(&title, 80, terms);
            let mut header = format!("{} {kind} {norm}: {title}", stamp.get(..10)?);
            if !own_memory {
                header.push_str(&format!(" (project {name})"));
            }
            Some(MemoryWrite {
                path: memory_path,
                header,
                notes,
                added_source: match source_yaml {
                    Some(yaml) => Some(yaml?),
                    None => None,
                },
            })
        };
        (Some(count), memory)
    } else {
        (None, None)
    };
    let status = notes.map_or_else(
        || REF_ONLY.to_owned(),
        |count| format!("absorbed: {count} note(s)"),
    );
    // `projects.check`: every source saved as `norm`.
    let mut hits = 0usize;
    for source in list.iter_mut() {
        let Canon::Map(pairs) = source else {
            return None;
        };
        if get(pairs, "ref") != Some(&Canon::Str(norm.into())) {
            continue;
        }
        hits += 1;
        put(pairs, "checked_at", Canon::Str(stamp.into()));
        pop(pairs, "stale_reason");
        put(pairs, "status", Canon::Str(status.clone()));
    }
    events.push(vec![
        ("action", quoted("check")),
        ("count", hits.to_string()),
        ("status", quoted("ok")),
    ]);
    let out = if let Some(count) = notes {
        events.push(vec![
            ("action", quoted("absorb")),
            ("count", count.to_string()),
            ("status", quoted("ok")),
        ]);
        if count == 0 {
            format!("absorbed {kind} {norm} into {name}\n")
        } else if memory.is_some() {
            format!("absorbed {kind} {norm} into {name}: {count} note(s) written to the project memory\n")
        } else {
            lines(&format!("no memory path, so the notes were not saved (fix: careerbrew work project memory {name} <path>)"))
        }
    } else {
        lines("reading business data is off here: stored the ref and date only (run it in your terminal, or a plugin sets agent_may_read_business)")
    };
    Some(Plan::Save {
        yaml: save_yaml(&every)?,
        out,
        events,
        memory,
    })
}

pub(super) fn usable_notes(ctx: &Ctx, notes: &str, doc: Option<&str>) -> Option<()> {
    let path = crate::events::expand_user(notes, std::env::var("HOME").ok())?;
    let path = ctx.root.join(path);
    let usable = if path.starts_with(&ctx.root) {
        super::record_state::usable(&ctx.root, &path)
    } else {
        path.is_absolute()
            && path.parent().is_some_and(std::path::Path::is_dir)
            && path.symlink_metadata().map_or_else(
                |error| error.kind() == std::io::ErrorKind::NotFound,
                |meta| meta.is_file(),
            )
    };
    (usable
        && !doc.is_some_and(|doc| {
            path.canonicalize().ok().as_deref() == Some(std::path::Path::new(doc))
        }))
    .then_some(())
}

/// Match the memory synchronizer's lock order. Keep the project lock
/// through path selection, catch-up, append, and the source stamp.
fn save_memory(
    ctx: &Ctx,
    store: &Store,
    doc: Option<&str>,
    plan: impl Fn() -> Option<Plan>,
) -> Outcome {
    use careerbrew_memory::memory_sync::{append_locked, with_lock};
    let changed = || {
        careerbrew_memory::error(
            "ProjectError",
            "the project memory changed before notes could be written",
        )
    };
    let write_error = || careerbrew_memory::error("OSError", "could not confirm the project write");
    let file = ctx.root.join("work/projects.yaml");
    let result = with_lock(&ctx.root, || {
        careerbrew_projects::projects::with_lock(&ctx.root, || {
            let Some(Plan::Save {
                memory: Some(memory),
                ..
            }) = plan()
            else {
                return Err(changed());
            };
            usable_notes(ctx, &memory.path, doc).ok_or_else(changed)?;
            if let Some(yaml) = &memory.added_source {
                store.write_text(&file, yaml).map_err(|_| write_error())?;
                emit_json(
                    ctx,
                    "work.project",
                    &[("action", quoted("source")), ("status", quoted("ok"))],
                );
            }
            let (yaml, out, events) = append_locked(
                &ctx.root,
                &memory.path,
                &memory.header,
                &memory.notes,
                || match plan() {
                    Some(Plan::Save {
                        yaml,
                        out,
                        events,
                        memory: Some(latest),
                    }) if latest.path == memory.path
                        && latest.header == memory.header
                        && latest.notes == memory.notes
                        && latest.added_source.is_none() =>
                    {
                        Ok((yaml, out, events))
                    }
                    _ => Err(changed()),
                },
            )?;
            store.write_text(&file, &yaml).map_err(|_| write_error())?;
            for fields in &events {
                emit_json(ctx, "work.project", fields);
            }
            Ok(out)
        })
    });
    match result {
        Ok(stdout) => super::rust16::out(stdout, 0),
        Err(error) => super::rust14::cli_error(
            ctx,
            "work.project",
            &error.class.to_ascii_lowercase(),
            "could not confirm the source notes and stamp; check project memory before retrying",
        ),
    }
}

/// The note lines `research.read` makes of a list of pull requests.
pub(super) fn pull_notes(pulls: &[serde_json::Value], terms: &[String]) -> Option<Vec<String>> {
    let merged = |pull: &serde_json::Value| {
        pull.get("merged_at")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|stamp| !stamp.is_empty())
    };
    let merged_count = pulls.iter().filter(|pull| merged(pull)).count();
    let mut notes = vec![format!(
        "{} PR(s) updated, {merged_count} merged",
        pulls.len()
    )];
    for pull in pulls.iter().take(7) {
        let number = pull.get("number")?.as_i64()?;
        let state = if merged(pull) {
            "merged"
        } else {
            pull.get("state")
                .map_or(Some(""), serde_json::Value::as_str)?
        };
        let title = pull
            .get("title")
            .map_or(Some(""), serde_json::Value::as_str)?;
        let title = careerbrew_policy::outputs::cut(title, 120, terms);
        notes.push(format!("PR #{number} {state}: {title}"));
    }
    Some(notes)
}

/// Keep the file body out of events and command output. The file is read as
/// Python's `_read` reads it: a relative path starts at the data root, a
/// symlink is followed, and no size limits it.
///
/// `Err` is the reason Python records for a file that is not text. None for a
/// file only Python can report (it cannot be opened, or its seal).
pub(super) fn local_notes(
    store: &Store,
    root: &std::path::Path,
    kind: &str,
    norm: &str,
    terms: &[String],
) -> Option<Result<Vec<String>, String>> {
    let file = root.join(norm);
    if !file.is_file() {
        return None;
    }
    let text = if file.starts_with(root) {
        match store.read_text(&file, None, false) {
            Ok(text) => text?,
            Err(StoreError::Utf8) => {
                return Some(Err(format!(
                    "{kind} could not be read (UnicodeDecodeError)"
                )))
            }
            Err(_) => return None,
        }
    } else {
        // `errors="replace"`, as Python reads a file outside the data root.
        String::from_utf8_lossy(&std::fs::read(&file).ok()?).into_owned()
    };
    Some(Ok(key_lines(&text, terms)))
}

/// The text as Python's `re` reads it, to match on a copy. Python's `\w` is a
/// letter or a number: a mark or a joiner beside a word ends it there, so each
/// is a plain sign here.
fn as_python(text: &str) -> String {
    static WORD: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let word =
        WORD.get_or_init(|| regex::Regex::new(r"^[\p{L}\p{N}]$").expect("fixed word pattern"));
    text.chars()
        .map(|c| match c {
            // `\s` in Python holds this one too.
            '\u{1f}' => ' ',
            // Python's `(?i)` reads both as `i`.
            '\u{130}' | '\u{131}' => 'i',
            _ if c.is_ascii() || c.is_whitespace() => c,
            _ if word.is_match(c.encode_utf8(&mut [0; 4])) => c,
            _ => '!',
        })
        .collect()
}

/// `research._key_lines`: the lines that look like a decision, a date or a
/// question.
pub(super) fn key_lines(text: &str, terms: &[String]) -> Vec<String> {
    const MAX_NOTES: usize = 8;
    static KEY_LINE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let key_line = KEY_LINE.get_or_init(|| regex::Regex::new(r"(?i)\b(decid\w*|agreed|scope|deadline|due|launch|ship|blocked|risk|owner|action|todo|open question|\d{4}-\d{2}-\d{2})\b|\?\s*$").expect("fixed note pattern"));
    careerbrew_policy::text::splitlines(text)
        .into_iter()
        .map(|line| line.trim_matches([' ', '-', '*', '#', '\t']))
        .filter(|line| key_line.is_match(&as_python(line)))
        .take(MAX_NOTES)
        .map(|line| careerbrew_policy::outputs::cut(line, 200, terms))
        .collect()
}

/// Some when `normalize_sources` keeps this source's ref as saved: a
/// marked reference (not a tracker), or Python's `_source_ref(kind, ref)`
/// returns it unchanged or raises (`ValueError` keeps the ref). None for
/// every ref it would change and every ref this port cannot judge.
fn kept_as_is(kind: &str, reference: &str, marked: Option<&Canon>) -> Option<()> {
    if marked == Some(&Canon::Bool(true)) && kind != "tracker" {
        return Some(());
    }
    match refs::source_ref(kind, reference)? {
        Ok(saved) if saved != reference => None,
        _ => Some(()),
    }
}

/// Some when `projects.normalize_sources()` would change nothing: every
/// saved ref is kept as is and no project holds one source twice.
pub(super) fn normalized_already(every: &[(String, Canon)]) -> Option<()> {
    for (_, record) in every {
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for source in sources_of(record)? {
            let (k, r) = kind_ref(source)?;
            let reference = get(plain_map(source)?, "reference");
            kept_as_is(k, r, reference)?;
            if seen.contains(&(k, r)) {
                return None;
            }
            seen.push((k, r));
        }
    }
    Some(())
}

/// Normalize and merge the source rows in stored order before adding one.
/// With `keep_unread`, a ref the normalizer cannot read stays as saved.
pub(super) fn normalize_for_add(every: &mut [(String, Canon)], keep_unread: bool) -> Option<()> {
    for (_, record) in every {
        let Canon::Map(fields) = record else {
            return None;
        };
        let Some(Canon::List(sources)) = fields.iter_mut().find_map(|(key, value)| {
            matches!(key, Canon::Str(key) if key == "sources").then_some(value)
        }) else {
            return None;
        };
        let mut normalized: Vec<(String, String, Pairs)> = Vec::new();
        for source in sources.iter() {
            let row = plain_map(source)?;
            let (kind, reference) = kind_ref(source)?;
            let marked = get(row, "reference") == Some(&Canon::Bool(true));
            let saved = if marked && kind != "tracker" {
                reference.to_owned()
            } else {
                match refs::source_ref(kind, reference)
                    .or_else(|| refs::outside_ascii(kind, reference))
                {
                    Some(found) => found.unwrap_or_else(|()| reference.to_owned()),
                    None if keep_unread => reference.to_owned(),
                    None => return None,
                }
            };
            if let Some((_, _, earlier)) = normalized
                .iter_mut()
                .find(|(k, r, _)| k == kind && r == &saved)
            {
                if marked {
                    careerbrew_projects::views::set(earlier, "reference", Canon::Bool(true));
                }
                continue;
            }
            let mut row = row.to_vec();
            if saved != reference {
                careerbrew_projects::views::set(&mut row, "ref", Canon::Str(saved.clone()));
                careerbrew_projects::views::set(&mut row, "checked_at", Canon::Null);
                careerbrew_projects::views::set(&mut row, "status", Canon::Str(String::new()));
                row.retain(|(key, _)| key != &Canon::Str("stale_reason".into()));
            }
            normalized.push((kind.to_owned(), saved, row));
        }
        *sources = normalized
            .into_iter()
            .map(|(_, _, row)| Canon::Map(row))
            .collect();
    }
    Some(())
}

/// `add_source`'s change to one record: the new source last, and the same
/// kind and ref dropped from its proposals.
pub(super) fn append_source(
    every: &mut [(String, Canon)],
    name: &str,
    kind: &str,
    norm: &str,
) -> Option<()> {
    let record = record_mut(every, name)?;
    let proposed = match get(record, "proposed") {
        None => Vec::new(),
        Some(Canon::List(items)) => {
            let mut kept = Vec::new();
            for item in items {
                let pairs = plain_map(item)?;
                let same = get(pairs, "kind")? == &Canon::Str(kind.into())
                    && get(pairs, "ref")? == &Canon::Str(norm.into());
                if !same {
                    kept.push(item.clone());
                }
            }
            kept
        }
        Some(_) => return None,
    };
    let Some(Canon::List(list)) = get_mut(record, "sources") else {
        return None;
    };
    list.push(Canon::Map(vec![
        (Canon::Str("kind".into()), Canon::Str(kind.into())),
        (Canon::Str("ref".into()), Canon::Str(norm.into())),
        (Canon::Str("checked_at".into()), Canon::Null),
        (Canon::Str("status".into()), Canon::Str(String::new())),
    ]));
    put(record, "proposed", Canon::List(proposed));
    Some(())
}

/// `projects.add_source` for an accepted source suggestion (#1833): the
/// same readers and merge as `work project source`, on the locked map.
pub(super) fn accepted_source(
    projects: &mut careerbrew_day::inbox::Pairs,
    name: &str,
    kind: &str,
    reference: &str,
) -> careerbrew_day::inbox::R<()> {
    use careerbrew_day::inbox::Stop;

    let unread = || Stop::Refuse("a project source has a form this reader cannot check");
    let raise = |message: String| Stop::Raise {
        class: "ProjectError",
        message,
    };
    if !["doc", "tracker", "repo", "chat", "memory", "url"].contains(&kind) {
        return Err(raise(format!(
            "unknown source kind {kind}; use one of doc, tracker, repo, chat, memory, url"
        )));
    }
    let kind = if kind == "repo"
        && reference.contains("://")
        && refs::pages_link(reference.trim()).ok_or_else(unread)?
    {
        "url"
    } else {
        kind
    };
    let reference = reference.trim();
    let norm = match refs::source_ref(kind, reference).ok_or_else(unread)? {
        Ok(norm) => norm,
        Err(()) => {
            let Some(Ok((found, _))) = refs::detect(reference) else {
                return Err(unread());
            };
            return Err(raise(format!(
                "source link has kind {found}, not {kind}; use work project source <name> {found} <ref>"
            )));
        }
    };
    let mut every = projects
        .iter()
        .map(|(key, record)| match key {
            Canon::Str(key) => Ok((key.clone(), record.clone())),
            _ => Err(unread()),
        })
        .collect::<careerbrew_day::inbox::R<Vec<_>>>()?;
    normalize_for_add(&mut every, false).ok_or_else(unread)?;
    if let Some(message) = unknown_text(&every, name).ok_or_else(unread)? {
        return Err(raise(message));
    }
    let sources = every
        .iter()
        .find(|(saved, _)| saved == name)
        .and_then(|(_, record)| sources_of(record))
        .ok_or_else(unread)?;
    if sources.iter().any(|s| kind_ref(s) == Some((kind, &norm))) {
        return Err(raise(format!(
            "{kind} {norm} is already a source of {name}"
        )));
    }
    append_source(&mut every, name, kind, &norm).ok_or_else(unread)?;
    *projects = every
        .into_iter()
        .map(|(key, record)| (Canon::Str(key), record))
        .collect();
    Ok(())
}

/// `work project source <name> <kind> <ref>` (#452): `projects.add_source`
/// with its canonical ref (`_source_ref`: a tracker link saves its key, a
/// GitHub tree link its `owner/repo`, `#C...` its channel id), the
/// "already a source" and unknown-project errors, and the refusal of a
/// link saved under another kind (an item link as a `repo`). Served only
/// when `normalize_sources` would change nothing, for one line of text with
/// no space around it. The caller (`rust24`) has checked the kind.
pub(super) fn source(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = args
        .text("name")
        .filter(|n| !n.is_empty() && printable(n))?;
    let given = args.text("kind")?;
    let raw = args.text("ref")?;
    if raw.is_empty() || !super::rust24::typed_line(raw) || raw.trim() != raw {
        return None;
    }
    let kind = if given == "repo" && raw.contains("://") && refs::pages_link(raw)? {
        "url"
    } else {
        given
    };
    let norm = match refs::source_ref(kind, raw)
        .or_else(|| (!printable(raw)).then(|| refs::outside_ascii(kind, raw))?)?
    {
        Ok(norm) => norm,
        Err(()) => {
            // `_source_ref` raises inside the writer, before `_load()`.
            let Ok((found, _)) = refs::detect(raw)? else {
                return None;
            };
            under_lock(ctx, || ())?;
            return project_error(ctx, &format!("source link has kind {found}, not {kind}; use work project source <name> {found} <ref>"));
        }
    };
    let vault = vault_context()?;
    let store = vault.store();
    let work = ctx.root.join("work");
    if !(work.is_dir() || absent(&work)) {
        return None;
    }
    let plan = || -> Option<Plan> {
        let mut every = load_projects(&store, &ctx.root)?;
        let old = every.clone();
        normalize_for_add(&mut every, false)?;
        if let Some(message) = unknown_text(&every, name)? {
            return (old == every).then_some(Plan::Error {
                message,
                locked: true,
            });
        }
        let sources = sources_of(&every.iter().find(|(n, _)| n == name)?.1)?;
        if sources.iter().any(|s| kind_ref(s) == Some((kind, &norm))) {
            return (old == every).then_some(Plan::Error {
                message: format!("{kind} {norm} is already a source of {name}"),
                locked: true,
            });
        }
        append_source(&mut every, name, kind, &norm)?;
        Some(Plan::Save {
            yaml: save_yaml(&every)?,
            out: format!("source added to {name}: {kind} {raw}\n"),
            events: vec![vec![("action", quoted("source")), ("status", quoted("ok"))]],
            memory: None,
        })
    };
    plan()?;
    if !super::record_state::usable(&ctx.root, &work.join(".projects.yaml.lock")) {
        return None;
    }
    let file = work.join("projects.yaml");
    let done = under_lock(ctx, || -> Option<Plan> {
        let again = plan()?;
        if let Plan::Save { yaml, .. } = &again {
            if store.write_text(&file, yaml).is_err() {
                return Some(Plan::Error {
                    message: "could not confirm the project write; check work project show before trying again".into(),
                    locked: true,
                });
            }
        }
        Some(again)
    }).flatten();
    let Some(done) = done else {
        return project_error(
            ctx,
            "could not confirm the project write; check work project show before trying again",
        );
    };
    match done {
        Plan::Save { out, events, .. } => {
            for fields in &events {
                emit_json(ctx, "work.project", fields);
            }
            said(out, 0)
        }
        Plan::Error { message, .. } => project_error(ctx, &message),
        Plan::Print(_) => None,
    }
}

/// `re.fullmatch(r"#[CGD][A-Z0-9]+", ref)`.
fn channel_id(reference: &str) -> bool {
    let Some(rest) = reference.strip_prefix('#') else {
        return false;
    };
    let mut chars = rest.chars();
    matches!(chars.next(), Some('C' | 'G' | 'D'))
        && !rest[1..].is_empty()
        && rest[1..]
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `research.match_project(kind, norm)`: Ok(name), or Err with the
/// `ProjectError` text of no match or a tie.
fn matched(
    every: &[(String, Canon)],
    kind: &str,
    norm: &str,
    document: Option<&str>,
) -> Option<Result<String, String>> {
    let mine = refs::tokens(kind, norm)?;
    let lower = norm.to_ascii_lowercase();
    let mut scores: Vec<(&str, usize)> = Vec::new();
    let document = document.map(as_python);
    for (name, record) in every {
        if !printable(name) {
            return None;
        }
        if get(plain_map(record)?, "archived_at").is_some_and(truthy) {
            continue;
        }
        let mut score = 0usize;
        for source in sources_of(record)? {
            let (k, r) = kind_ref(source)?;
            let theirs = refs::tokens(k, r)?;
            score += mine.iter().filter(|t| theirs.contains(t)).count();
        }
        let mentions = document.as_deref().is_some_and(|text| {
            // A letter of any language beside the name makes another word.
            let pattern = format!(r"(?i)\b{}\b", regex::escape(name));
            regex::Regex::new(&pattern).is_ok_and(|pattern| pattern.is_match(text))
        });
        if lower.contains(name.as_str()) || mentions {
            score += 1;
        }
        if score > 0 {
            scores.push((name, score));
        }
    }
    let Some(best) = scores.iter().map(|(_, s)| *s).max() else {
        return Some(Err(format!(
            "no project matches {norm} (fix: name it: careerbrew work project absorb <project> {norm})"
        )));
    };
    let mut top: Vec<&str> = scores
        .iter()
        .filter(|(_, s)| *s == best)
        .map(|(n, _)| *n)
        .collect();
    top.sort_unstable();
    if top.len() > 1 {
        return Some(Err(format!(
            "{norm} matches {} equally (fix: name one: careerbrew work project absorb <project> {norm})",
            top.join(", ")
        )));
    }
    Some(Ok(top[0].to_owned()))
}

/// `calendar.now().astimezone(UTC).isoformat(timespec="seconds")`.
pub(super) fn utc_now(ctx: &Ctx, store: &Store) -> Option<String> {
    use chrono::TimeZone;
    let settings: Pairs = match store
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

/// `work linkedin --since <text>`: Python's line for a value that is not a
/// `YYYY-MM-DD` date `date.fromisoformat` reads; None for every other form.
pub(super) fn linkedin(args: &Parsed, _ctx: &Ctx) -> Option<Outcome> {
    let since = args.text("since").filter(|s| !s.is_empty())?;
    // `\d` takes other scripts' digits too: leave those to Python.
    if !since.is_ascii() || valid_day(since) {
        return None;
    }
    // A bad date stops the command before these are used (#1846).
    args.accept(&["role", "max", "show", "pack"]);
    said(
        "--since takes a date as YYYY-MM-DD, such as 2026-09-01\n".to_owned(),
        2,
    )
}

/// `re.fullmatch(r"\d{4}-\d{2}-\d{2}", s)` and `date.fromisoformat(s)`.
pub(super) fn valid_day(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |from: usize, to: usize| -> Option<u32> {
        let part = &text[from..to];
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day)) = (num(0, 4), num(5, 7), num(8, 10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}
